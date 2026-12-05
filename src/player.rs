//! Players: launching IINA or mpv, and controlling them over mpv's JSON IPC
//! socket (`--input-ipc-server`). IINA embeds mpv and opens the same socket
//! when given `--mpv-input-ipc-server=PATH`; see docs/adr/0001.

use crate::domain::Mode;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

const IO_TIMEOUT: Duration = Duration::from_secs(3);

/// Where a loaded Video goes in the Player's Queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// Replace what is playing.
    Now,
    /// Add to the end of the Queue; starts playing if the Player is idle.
    Queue,
}

/// Now Playing, as read from a Player.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub title: Option<String>,
    pub position: Option<f64>,
    pub duration: Option<f64>,
    pub paused: bool,
    pub queue_pos: Option<usize>,
    /// Titles of every Queue entry, in order.
    pub queue: Vec<String>,
}

/// Controls one Player through its IPC socket. Cheap to clone; each call opens
/// its own short connection, so a Player that closed shows up as an error.
#[derive(Debug, Clone)]
pub struct Ipc {
    path: PathBuf,
}

struct Conn {
    lines: Lines<BufReader<OwnedReadHalf>>,
    w: OwnedWriteHalf,
    next_id: u64,
}

impl Conn {
    async fn open(path: &Path) -> Result<Self> {
        let s = tokio::time::timeout(IO_TIMEOUT, UnixStream::connect(path))
            .await
            .context("player socket timeout")?
            .with_context(|| format!("player socket {}", path.display()))?;
        let (r, w) = s.into_split();
        Ok(Conn { lines: BufReader::new(r).lines(), w, next_id: 1 })
    }

    /// Send one command; return its `data`. mpv interleaves unsolicited
    /// event lines, so replies are matched by request_id.
    async fn call(&mut self, command: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({"command": command, "request_id": id});
        self.w.write_all(format!("{msg}\n").as_bytes()).await?;
        loop {
            let line = tokio::time::timeout(IO_TIMEOUT, self.lines.next_line())
                .await
                .context("player reply timeout")??
                .ok_or_else(|| anyhow!("player closed the socket"))?;
            let reply: Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(_) => continue,
            };
            if reply.get("request_id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            return match reply["error"].as_str() {
                Some("success") => Ok(reply.get("data").cloned().unwrap_or(Value::Null)),
                Some(e) => bail!("{e}"),
                None => bail!("malformed player reply"),
            };
        }
    }

    async fn property(&mut self, name: &str) -> Result<Option<Value>> {
        match self.call(json!(["get_property", name])).await {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.to_string() == "property unavailable" => Ok(None),
            Err(e) => Err(e),
        }
    }
}

impl Ipc {
    pub fn new(path: &Path) -> Self {
        Ipc { path: path.to_path_buf() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    async fn send(&self, commands: Vec<Value>) -> Result<()> {
        let mut c = Conn::open(&self.path).await?;
        for cmd in commands {
            c.call(cmd).await?;
        }
        Ok(())
    }

    pub async fn load(&self, stream: &str, title: &str, mode: Mode, at: Placement) -> Result<()> {
        let mut opts = json!({"force-media-title": title});
        // IINA keeps vid=no from a Listen for every later file, so Watch must
        // turn video back on.
        opts["vid"] = json!(match mode {
            Mode::Listen => "no",
            Mode::Watch => "auto",
        });
        let flag = match at {
            Placement::Now => "replace",
            Placement::Queue => "append-play",
        };
        let mut c = Conn::open(&self.path).await?;
        c.call(json!(["loadfile", stream, flag, -1, opts])).await?;
        // A Player whose Queue ended waits on the last frame (keep-open), so
        // append-play does not start the new Video. Move on to it.
        let ended = at == Placement::Queue
            && c.property("eof-reached").await?.and_then(|v| v.as_bool()) == Some(true);
        if ended {
            c.call(json!(["playlist-next", "force"])).await?;
        }
        // IINA keeps the paused state across loads; playing now means playing.
        if at == Placement::Now || ended {
            c.call(json!(["set_property", "pause", false])).await?;
        }
        Ok(())
    }

    pub async fn toggle_pause(&self) -> Result<()> {
        self.send(vec![json!(["cycle", "pause"])]).await
    }

    pub async fn next(&self) -> Result<()> {
        self.send(vec![json!(["playlist-next", "force"])]).await
    }

    /// Jump to Queue entry `index` (0-based) and play it.
    pub async fn play_index(&self, index: usize) -> Result<()> {
        self.send(vec![
            json!(["playlist-play-index", index]),
            json!(["set_property", "pause", false]),
        ])
        .await
    }

    pub async fn remove_index(&self, index: usize) -> Result<()> {
        self.send(vec![json!(["playlist-remove", index])]).await
    }

    pub async fn seek(&self, seconds: f64) -> Result<()> {
        self.send(vec![json!(["seek", seconds, "relative"])]).await
    }

    pub async fn status(&self) -> Result<Status> {
        let mut c = Conn::open(&self.path).await?;
        let title = c.property("media-title").await?.and_then(|v| v.as_str().map(String::from));
        let position = c.property("time-pos").await?.and_then(|v| v.as_f64());
        let duration = c.property("duration").await?.and_then(|v| v.as_f64());
        let paused = c.property("pause").await?.and_then(|v| v.as_bool()).unwrap_or(false);
        let queue_pos = c
            .property("playlist-pos")
            .await?
            .and_then(|v| v.as_i64())
            .filter(|p| *p >= 0)
            .map(|p| p as usize);
        let queue = c
            .property("playlist")
            .await?
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .map(|e| {
                e.get("title")
                    .or_else(|| e.get("filename"))
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_string()
            })
            .collect();
        Ok(Status { title, position, duration, paused, queue_pos, queue })
    }
}

/// Which program plays Videos.
#[derive(Debug, Clone)]
pub enum Backend {
    /// IINA's command-line launcher (macOS). Path to `iina-cli`.
    Iina(PathBuf),
    /// mpv on PATH (Linux).
    Mpv,
}

impl Backend {
    /// IINA if installed, otherwise mpv.
    pub fn detect() -> Backend {
        let home = std::env::var("HOME").unwrap_or_default();
        for app in [format!("{home}/Applications/IINA.app"), "/Applications/IINA.app".into()] {
            let cli = PathBuf::from(&app).join("Contents/MacOS/iina-cli");
            if cli.exists() {
                return Backend::Iina(cli);
            }
        }
        Backend::Mpv
    }
}

/// Start a new Player playing `stream`, with its IPC socket at `socket`.
/// Returns once the socket accepts connections.
pub async fn launch(
    backend: &Backend,
    socket: &Path,
    stream: &str,
    title: &str,
    mode: Mode,
) -> Result<Ipc> {
    let _ = std::fs::remove_file(socket);
    let sock = socket.display().to_string();
    let mut cmd = match backend {
        Backend::Iina(cli) => {
            let mut c = tokio::process::Command::new(cli);
            c.arg("--no-stdin")
                .arg("--separate-windows")
                .arg(format!("--mpv-input-ipc-server={sock}"))
                .arg("--mpv-hwdec=videotoolbox")
                .arg("--mpv-ytdl=no")
                .arg("--mpv-keep-open=yes")
                .arg("--mpv-cache=yes")
                .arg("--mpv-demuxer-max-bytes=150MiB")
                .arg(format!("--mpv-force-media-title={title}"));
            if mode == Mode::Listen {
                // A live stream has no audio-only Stream; music mode would show its video.
                c.arg("--music-mode").arg("--mpv-vid=no");
            }
            c.arg(stream);
            c
        }
        Backend::Mpv => {
            let mut c = tokio::process::Command::new("mpv");
            c.arg(format!("--input-ipc-server={sock}"))
                .arg("--hwdec=auto-safe")
                .arg("--ytdl=no")
                .arg("--idle=yes")
                .arg("--force-window=yes")
                .arg("--cache=yes")
                .arg("--demuxer-max-bytes=150MiB")
                .arg(format!("--force-media-title={title}"));
            if mode == Mode::Listen {
                c.arg("--vid=no");
            }
            c.arg(stream);
            c
        }
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    cmd.process_group(0); // the Player outlives kinetube and ignores its Ctrl-C
    cmd.spawn().context("starting the player")?;

    let ipc = Ipc::new(socket);
    wait_ready(&ipc, Duration::from_secs(15)).await?;
    // IINA can come up paused; a new Player should be playing.
    let _ = ipc.send(vec![json!(["set_property", "pause", false])]).await;
    Ok(ipc)
}

/// Wait until the Player answers on its socket AND has its first Video in
/// the Queue. IINA opens the socket before loading that Video, and the load
/// replaces the playlist, so anything queued earlier would be lost.
pub async fn wait_ready(ipc: &Ipc, timeout: Duration) -> Result<()> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if let Ok(s) = ipc.status().await {
            if !s.queue.is_empty() {
                return Ok(());
            }
        }
        if tokio::time::Instant::now() >= deadline {
            bail!("the player was not ready within {}s", timeout.as_secs());
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}
