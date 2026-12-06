//! Adapter around the yt-dlp command. Everything kinetube knows about YouTube
//! comes through here: Feeds, Details and Streams.

use crate::domain::{Feed, Video};
pub use crate::helper::HelperCommand;
use crate::helper::{Helper, HelperError};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// How many Videos a Search or Channel lists.
pub const LIST_LEN: usize = 40;

/// The yt-dlp URL or pseudo-URL that lists a Feed.
pub fn feed_target(feed: &Feed) -> String {
    match feed {
        Feed::Home => ":ytrec".into(),
        Feed::Subscriptions => ":ytsubs".into(),
        Feed::WatchLater => ":ytwatchlater".into(),
        Feed::Search(q) => format!("ytsearch{LIST_LEN}:{q}"),
        Feed::Channel { url, query: None, .. } => format!("{url}/videos"),
        Feed::Channel { url, query: Some(q), .. } => {
            format!("{url}/search?query={}", percent_encode(q))
        }
    }
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[derive(Deserialize)]
struct FlatList {
    #[serde(default)]
    entries: Vec<FlatEntry>,
}

#[derive(Deserialize)]
struct FlatEntry {
    id: Option<String>,
    title: Option<String>,
    channel: Option<String>,
    uploader: Option<String>,
    channel_url: Option<String>,
    duration: Option<f64>,
    view_count: Option<u64>,
    live_status: Option<String>,
}

/// Parse `yt-dlp --flat-playlist -J` output into Videos, keeping order.
/// Entries without an ID or title (deleted or private) are skipped.
pub fn parse_feed(json: &str) -> Result<Vec<Video>> {
    let list: FlatList = serde_json::from_str(json).context("yt-dlp feed JSON")?;
    Ok(list
        .entries
        .into_iter()
        .filter_map(|e| {
            let id = e.id?;
            let title = e.title?;
            Some(Video {
                id,
                title,
                channel: e.channel.or(e.uploader),
                channel_url: e.channel_url,
                duration: e.duration.map(|d| d as u64),
                views: e.view_count,
                live: e.live_status.as_deref() == Some("is_live"),
            })
        })
        .collect())
}

#[derive(Deserialize)]
struct FullVideo {
    description: Option<String>,
    upload_date: Option<String>,
    view_count: Option<u64>,
    like_count: Option<u64>,
    channel: Option<String>,
    uploader: Option<String>,
    channel_url: Option<String>,
    #[serde(default)]
    formats: Vec<Format>,
}

#[derive(Deserialize)]
struct Format {
    url: Option<String>,
    protocol: Option<String>,
    vcodec: Option<String>,
    acodec: Option<String>,
    height: Option<u32>,
    ext: Option<String>,
    language: Option<String>,
    abr: Option<f64>,
}

impl Format {
    fn has_audio(&self) -> bool {
        matches!(self.acodec.as_deref(), Some(a) if a != "none")
    }
    fn has_video(&self) -> bool {
        matches!(self.vcodec.as_deref(), Some(v) if v != "none")
    }
    /// English first, then untagged, then any other language (dubs).
    fn language_rank(&self) -> u8 {
        match self.language.as_deref() {
            Some(l) if l.starts_with("en") => 2,
            None => 1,
            Some(_) => 0,
        }
    }
}

/// Parse `yt-dlp -J <video>` output into Details and the Streams for both Modes.
///
/// Watch: one stream per height with H.264 video AND audio together.
/// H.264 is the codec the target Macs decode in hardware; VP9/AV1 would be
/// decoded on the CPU. One combined stream avoids joining separate video and
/// audio streams, which IINA does not do. English audio first, across all
/// heights; within a height, HLS (YouTube's combined streams above 360p are
/// all HLS). `Resolved::stream` picks a height for the Quality.
///
/// Listen: audio only, English first, then m4a, then bitrate. Live streams
/// have no audio-only formats and use their smallest combined stream.
pub fn parse_resolved(json: &str) -> Result<crate::domain::Resolved> {
    let v: FullVideo = serde_json::from_str(json).context("yt-dlp video JSON")?;

    let combined: Vec<&Format> = v
        .formats
        .iter()
        .filter(|f| f.url.is_some() && f.has_audio() && f.height.is_some())
        .filter(|f| f.vcodec.as_deref().is_some_and(|c| c.starts_with("avc1")))
        .collect();
    // The best audio language any combined Stream has. Every height uses
    // it, so a dub never wins by being taller.
    let language = combined.iter().map(|f| f.language_rank()).max();
    let combined: Vec<&Format> =
        combined.into_iter().filter(|f| Some(f.language_rank()) == language).collect();
    let mut heights: Vec<u32> = combined.iter().filter_map(|f| f.height).collect();
    heights.sort_unstable_by(|a, b| b.cmp(a));
    heights.dedup();
    let watch = heights
        .into_iter()
        .filter_map(|height| {
            combined
                .iter()
                .filter(|f| f.height == Some(height))
                .max_by_key(|f| f.protocol.as_deref().is_some_and(|p| p.starts_with("m3u8")))
                .and_then(|f| f.url.clone())
                .map(|url| crate::domain::WatchStream { height, url })
        })
        .collect();

    let listen = v
        .formats
        .iter()
        .filter(|f| f.url.is_some() && f.has_audio() && !f.has_video())
        .max_by_key(|f| {
            let m4a = f.ext.as_deref() == Some("m4a");
            (f.language_rank(), m4a, f.abr.unwrap_or(0.0) as u64)
        })
        .and_then(|f| f.url.clone())
        // Live streams have no audio-only formats. Fall back to the smallest
        // combined stream; the Player drops its video (`vid=no`).
        .or_else(|| {
            v.formats
                .iter()
                .filter(|f| f.url.is_some() && f.has_audio() && f.has_video())
                .max_by_key(|f| (f.language_rank(), std::cmp::Reverse(f.height.unwrap_or(0))))
                .and_then(|f| f.url.clone())
        });

    Ok(crate::domain::Resolved {
        details: crate::domain::Details {
            description: v.description.unwrap_or_default(),
            upload_date: v.upload_date,
            views: v.view_count,
            likes: v.like_count,
            channel: v.channel.or(v.uploader),
            channel_url: v.channel_url,
        },
        watch,
        listen,
    })
}

/// Settings for running yt-dlp. Read from the environment once at startup.
///
/// Stream lookups run in the lookup helper (`crate::helper`, ADR 0006) when
/// it starts, and in the folder build at `bin` when it can't, or once it has
/// exited. Feeds always use the folder build.
#[derive(Clone)]
pub struct YtDlp {
    pub bin: std::path::PathBuf,
    /// Browser whose YouTube login cookies yt-dlp reads.
    pub browser: String,
    helper: Option<HelperCommand>,
    state: Arc<HelperState>,
}

#[derive(Default)]
struct HelperState {
    started: tokio::sync::OnceCell<Result<Arc<Helper>, String>>,
    /// Whether the reason the helper can't be used has been told once.
    reason_logged: AtomicBool,
}

impl std::fmt::Debug for YtDlp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("YtDlp")
            .field("bin", &self.bin)
            .field("browser", &self.browser)
            .field("helper", &self.helper.as_ref().map(|h| &h.program))
            .finish()
    }
}

/// Which yt-dlp ran a lookup. The Log names it on each lookup line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// A forked child of the lookup helper.
    Helper,
    /// The folder build, one process per lookup.
    Folder,
}

impl std::fmt::Display for Via {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Via::Helper => "helper",
            Via::Folder => "yt-dlp",
        })
    }
}

/// A finished Stream lookup.
pub struct Outcome {
    pub via: Via,
    /// The priority of the lookup that gave this answer. In a race (see
    /// `YtDlp::race`), which of the two won.
    pub priority: Priority,
    /// Why the helper was not used, the first time a lookup falls back to
    /// the folder build (unless `start_helper` has told it already).
    pub no_helper_reason: Option<String>,
    pub result: Result<crate::domain::Resolved>,
}

/// A lookup run through `YtDlp::look_up_in_slot`.
pub struct Finished {
    pub outcome: Outcome,
    /// How long the lookup that answered ran, from when it started (after
    /// its wait for a slot).
    pub secs: f32,
    /// Whether a play lookup raced this Prefetch.
    pub raced: bool,
}

/// What `YtDlp::look_up_in_slot` reports as it goes, for the Log.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Progress {
    /// It got a slot and starts at this priority.
    Started(Priority),
    /// A play came for the Prefetch while it waited for a slot: it goes on
    /// as the play lookup, at normal priority, in the Prefetch's place.
    PlayTookThePlace,
    /// A play came for the running Prefetch, which has run this many
    /// seconds: a normal-priority lookup races it without a slot.
    Raced(f32),
}

/// The venv the helper runs on, under $HOME, unless `KINE_HELPER_VENV`
/// names another.
pub const HELPER_VENV: &str = ".local/opt/kine-helper";

/// The helper script, embedded in the binary. See `crate::helper`.
pub const HELPER_SCRIPT: &str = include_str!("helper.py");

impl YtDlp {
    pub fn new(bin: std::path::PathBuf, browser: String, helper: Option<HelperCommand>) -> Self {
        YtDlp { bin, browser, helper, state: Arc::default() }
    }

    /// `KINE_YTDLP`, `KINE_BROWSER` and `KINE_HELPER_VENV` override the
    /// defaults: yt-dlp from PATH (or ~/.local/bin), Safari on macOS /
    /// Firefox elsewhere, and the helper venv at ~/.local/opt/kine-helper.
    pub fn from_env() -> Self {
        let home = std::env::var("HOME").unwrap_or_default();
        let bin = std::env::var("KINE_YTDLP").map(Into::into).unwrap_or_else(|_| {
            let local = std::path::PathBuf::from(format!("{home}/.local/bin/yt-dlp"));
            if local.exists() { local } else { "yt-dlp".into() }
        });
        let default_browser = if cfg!(target_os = "macos") { "safari" } else { "firefox" };
        let browser = std::env::var("KINE_BROWSER").unwrap_or_else(|_| default_browser.into());
        let venv = std::env::var_os("KINE_HELPER_VENV")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(&home).join(HELPER_VENV));
        // -I: ignore PYTHON* variables, the user's site-packages and the
        // working directory. The venv's packages still load.
        let mut args: Vec<std::ffi::OsString> =
            vec!["-I".into(), "-c".into(), HELPER_SCRIPT.into(), browser.clone().into()];
        args.extend(LOOKUP_OPTIONS.iter().map(Into::into));
        let helper = HelperCommand::new(venv.join("bin/python"), args);
        YtDlp::new(bin, browser, Some(helper))
    }

    /// Start the lookup helper now, so the first lookup does not wait for
    /// it. Gives yt-dlp's version in the helper, or why lookups will use
    /// the folder build. A lookup starts it itself if this was not called.
    pub async fn start_helper(&self) -> Result<String, String> {
        let started = self.helper().await.map(|h| h.version.clone());
        if started.is_err() {
            self.state.reason_logged.store(true, Ordering::Relaxed);
        }
        started
    }

    /// The running helper's notes (its cookie reads), for the debug log
    /// file. `None` without a helper, or after the first call.
    pub async fn helper_notes(&self) -> Option<tokio::sync::mpsc::UnboundedReceiver<crate::helper::Note>> {
        self.helper().await.ok()?.take_notes()
    }

    async fn helper(&self) -> Result<Arc<Helper>, String> {
        let Some(cmd) = &self.helper else { return Err("no helper configured".into()) };
        let helper = self
            .state
            .started
            .get_or_init(|| async {
                let helper = Helper::start(cmd, &child_path()).await.map(Arc::new);
                // The helper caches players; the folder build does not.
                if helper.is_ok() {
                    let _ = tokio::task::spawn_blocking(|| keep_newest_cached_player(&player_cache_dir())).await;
                }
                helper
            })
            .await
            .clone()?;
        match helper.gone() {
            Some(reason) => Err(reason),
            None => Ok(helper),
        }
    }

    /// Without deno, yt-dlp can't solve YouTube's challenge and every
    /// lookup fails with "Requested format is not available".
    async fn run(&self, args: &[String], priority: Priority) -> Result<String> {
        let mut cmd = match priority {
            Priority::Normal => tokio::process::Command::new(&self.bin),
            // nice execs yt-dlp, so kill_on_drop below still reaches it.
            Priority::Low => {
                let mut c = tokio::process::Command::new("nice");
                c.args(["-n", "10"]).arg(&self.bin);
                c
            }
        };
        let out = cmd
            .env("PATH", child_path())
            .arg("--cookies-from-browser")
            .arg(&self.browser)
            .arg("--no-warnings")
            .args(args)
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
            .with_context(|| format!("running {}", self.bin.display()))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let line = err
                .lines()
                .rev()
                .find(|l| l.contains("ERROR"))
                .or_else(|| err.lines().last())
                .unwrap_or("yt-dlp failed")
                .trim_start_matches("ERROR: ")
                .to_string();
            anyhow::bail!(line);
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub async fn feed(&self, feed: &Feed) -> Result<Vec<Video>> {
        let json = self
            .run(&[
                "--flat-playlist".into(),
                "-J".into(),
                "-I".into(),
                format!("1:{LIST_LEN}"),
                feed_target(feed),
            ], Priority::Normal)
            .await?;
        parse_feed(&json)
    }

    pub async fn resolve(&self, video_id: &str) -> Result<crate::domain::Resolved> {
        self.look_up(video_id, Priority::Normal).await.result
    }

    /// `resolve` at low CPU priority: the UI and any playing Player get the
    /// CPU first. One lookup is ~7 s of CPU, close to a whole core on the
    /// target Macs.
    pub async fn prefetch(&self, video_id: &str) -> Result<crate::domain::Resolved> {
        self.look_up(video_id, Priority::Low).await.result
    }

    /// One Video's Stream lookup, saying which yt-dlp ran it. In the helper
    /// when it runs, else in the folder build. Dropping the future stops
    /// the lookup on either path. Both paths ask `LOOKUP_CLIENTS`, and an
    /// embed-disabled Video runs once more with yt-dlp's default clients.
    pub async fn look_up(&self, video_id: &str, priority: Priority) -> Outcome {
        let (via, no_helper_reason, json) = match self.lookup_json(video_id, priority, true).await {
            (_, reason, Err(e)) if is_embed_disabled(&e.to_string()) => {
                let (via, again, json) = self.lookup_json(video_id, priority, false).await;
                (via, reason.or(again), json)
            }
            first => first,
        };
        Outcome { via, priority, no_helper_reason, result: json.and_then(|j| parse_resolved(&j)) }
    }

    /// A play waits for `running`, a Prefetch of the same Video at nice 10:
    /// race a normal-priority lookup against it (ADR 0006). The first
    /// successful answer wins, and the other future is dropped, which
    /// cancels its helper child or kills its folder-build process. A failed
    /// first answer waits for the other; the race fails only if both do.
    pub async fn race(&self, video_id: &str, running: impl std::future::Future<Output = Outcome>) -> Outcome {
        let play = self.look_up(video_id, Priority::Normal);
        let (mut running, mut play) = (std::pin::pin!(running), std::pin::pin!(play));
        let (first, second) = tokio::select! {
            o = &mut running => if o.result.is_ok() { return o } else { (o, play.await) },
            o = &mut play => if o.result.is_ok() { return o } else { (o, running.await) },
        };
        let no_helper_reason = first.no_helper_reason.clone().or(second.no_helper_reason.clone());
        let winner = if second.result.is_ok() { second } else { first };
        Outcome { no_helper_reason, ..winner }
    }

    /// One Stream lookup that waits for one of `slots` first, so at most
    /// that many run at once (main.rs has 2). `play` fires when a play
    /// waits for this lookup, a Prefetch:
    /// - still waiting for a slot, it goes on as the play lookup at normal
    ///   priority, keeping its place in the queue for a slot;
    /// - already running, a normal-priority lookup races it (`race`)
    ///   without waiting for a slot, as the Prefetch holds one. So a race
    ///   can make 3 lookups run at once.
    pub async fn look_up_in_slot(
        &self,
        video_id: &str,
        priority: Priority,
        slots: &tokio::sync::Semaphore,
        mut play: Option<tokio::sync::oneshot::Receiver<()>>,
        mut progress: impl FnMut(Progress),
    ) -> Finished {
        let mut priority = priority;
        let _slot = {
            let mut acquire = std::pin::pin!(slots.acquire());
            loop {
                tokio::select! {
                    slot = &mut acquire => break slot,
                    () = fired(&mut play) => {
                        priority = Priority::Normal;
                        progress(Progress::PlayTookThePlace);
                    }
                }
            }
        };
        progress(Progress::Started(priority));
        let started = std::time::Instant::now();
        let mut lookup = std::pin::pin!(self.look_up(video_id, priority));
        tokio::select! {
            outcome = &mut lookup => {
                Finished { outcome, secs: started.elapsed().as_secs_f32(), raced: false }
            }
            () = fired(&mut play) => {
                progress(Progress::Raced(started.elapsed().as_secs_f32()));
                let raced = std::time::Instant::now();
                let outcome = self.race(video_id, lookup).await;
                let from = if outcome.priority == Priority::Normal { raced } else { started };
                Finished { outcome, secs: from.elapsed().as_secs_f32(), raced: true }
            }
        }
    }

    /// The `-J` JSON of one lookup, asking `LOOKUP_CLIENTS` or yt-dlp's
    /// default clients, in the helper or else the folder build.
    async fn lookup_json(
        &self,
        video_id: &str,
        priority: Priority,
        lookup_clients: bool,
    ) -> (Via, Option<String>, Result<String>) {
        let reason = match self.helper().await {
            Ok(helper) => {
                let clients = lookup_clients.then(|| {
                    LOOKUP_CLIENTS.strip_prefix("youtube:player_client=").unwrap_or(LOOKUP_CLIENTS)
                });
                let request = helper.lookup(video_id, priority == Priority::Low, clients);
                match request.answer().await {
                    Ok(json) => return (Via::Helper, None, Ok(json)),
                    Err(HelperError::Lookup(e)) => return (Via::Helper, None, Err(anyhow::anyhow!(e))),
                    Err(HelperError::Gone(reason)) => reason,
                }
            }
            Err(reason) => reason,
        };
        let fallback = (self.helper.is_some() && !self.state.reason_logged.swap(true, Ordering::Relaxed))
            .then_some(reason);
        let args = if lookup_clients { resolve_args(video_id) } else { default_client_args(video_id) };
        (Via::Folder, fallback, self.run(&args, priority).await)
    }
}

/// Resolves once `rx` gets its signal, and then never again. Never resolves
/// without one, or once its sender is dropped.
async fn fired(rx: &mut Option<tokio::sync::oneshot::Receiver<()>>) {
    if let Some(r) = rx {
        let got = r.await;
        *rx = None;
        if got.is_ok() {
            return;
        }
    }
    std::future::pending().await
}

/// The API clients a Stream lookup asks, as a yt-dlp `--extractor-args`
/// value. `web_embedded` gives the H.264 HLS Watch Streams and `tv_samsung`
/// gives format 18 and the Listen audio, so one lookup covers both Modes.
/// yt-dlp's default clients cost 0.2–0.3 s more and add nothing kinetube uses.
pub const LOOKUP_CLIENTS: &str = "youtube:player_client=web_embedded,tv_samsung";

/// yt-dlp arguments for one Video's lookup, asking only `LOOKUP_CLIENTS`.
pub fn resolve_args(video_id: &str) -> Vec<String> {
    let mut args = default_client_args(video_id);
    args.splice(0..0, ["--extractor-args".to_string(), LOOKUP_CLIENTS.to_string()]);
    args
}

/// `resolve_args` without the client argument: yt-dlp asks its default
/// clients. The retry when `is_embed_disabled`.
pub fn default_client_args(video_id: &str) -> Vec<String> {
    let mut args = vec!["-J".to_string()];
    args.extend(LOOKUP_OPTIONS.iter().map(|o| o.to_string()));
    args.push(format!("https://www.youtube.com/watch?v={video_id}"));
    args
}

/// yt-dlp options of every Stream lookup, on the folder build and in the
/// helper (which gets them as arguments). `--no-check-formats`: kinetube
/// chooses the Streams itself (`parse_resolved`), and yt-dlp's format test
/// waits 2 s and downloads part of a Stream on every lookup.
pub const LOOKUP_OPTIONS: &[&str] = &["--no-playlist", "--no-check-formats"];

/// Whether a lookup's error says YouTube refused `web_embedded` because the
/// Video has embedding turned off. yt-dlp reports it as
/// "Video unavailable. Playback on other websites has been disabled by the
/// video owner" (seen on MeJVWBSsPAY). Such a lookup runs once more with
/// `default_client_args`.
pub fn is_embed_disabled(error: &str) -> bool {
    error.contains("Playback on other websites has been disabled")
}

/// CPU priority of a lookup. A Prefetch runs at `Low` (nice 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Normal,
    Low,
}

/// yt-dlp's cache of preprocessed player JS, which the helper turns on:
/// `$XDG_CACHE_HOME/yt-dlp/challenge-solver`, or under ~/.cache.
pub fn player_cache_dir() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"));
    base.join("yt-dlp").join("challenge-solver")
}

/// Delete every cached player in `dir` except the newest. Each is ~4 MB and
/// yt-dlp never deletes them; a new one comes with every YouTube player
/// release. yt-dlp's other files there (its solver scripts) are left alone,
/// and so is a missing or empty folder.
pub fn keep_newest_cached_player(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(CACHED_PLAYER_PREFIX))
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort();
    files.pop();
    for (_, path) in files {
        let _ = std::fs::remove_file(path);
    }
}

/// How yt-dlp names a cached player: its cache key `player:<url>`, quoted
/// with `%` turned into `,` (`Cache._get_cache_fn`).
const CACHED_PLAYER_PREFIX: &str = "player,3A";

/// PATH for yt-dlp, with ~/.local/bin added so it finds deno even when kinetube
/// starts outside a login shell (a launcher, a desktop shortcut).
fn child_path() -> std::ffi::OsString {
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("HOME")
        .map(|h| std::path::PathBuf::from(h).join(".local/bin"))
        .into_iter()
        .collect();
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    std::env::join_paths(dirs).unwrap_or_default()
}
