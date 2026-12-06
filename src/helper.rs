//! Client for the lookup helper (ADR 0006): a Python process that lives for
//! the whole run, has imported yt-dlp and read the cookies once, and forks one
//! child per Stream lookup.
//!
//! The protocol is JSON lines over the helper's stdin and stdout.
//!
//! ```text
//! start     helper → {"ready": true, "yt_dlp": "2026.12.06"}
//! lookup    kine   → {"id": 7, "video": "<id>", "prefetch": false, "clients": "web_embedded,tv_samsung"}
//! answer    helper → {"id": 7, "bytes": N} and then N bytes of `yt-dlp -J` JSON
//!           helper → {"id": 7, "error": "<yt-dlp's error>"}
//!           helper → {"id": 7, "died": "<why>"}  (the child ended without an answer)
//! cancel    kine   → {"cancel": 7}      (no answer; the child is killed)
//! note      helper → {"log": "<text>"} or {"warn": "<text>"}, for the debug log
//! ```
//!
//! After each lookup child ends, answered or cancelled, the helper reads the
//! browser cookies again in a forked child of its own, so the next lookup
//! gets current ones and no lookup waits for the read. It notes each read.
//! A failed read keeps the old cookies. A lookup child notes how long its JS
//! challenge took.
//!
//! `clients` is left out for yt-dlp's default clients. A Prefetch child runs
//! at nice 10. Answers come in the order lookups finish, not the order they
//! were asked. Every child dies with the helper, however the helper ends.
//!
//! The helper counts as gone for the rest of the run when it exits, when it
//! is not ready within `HelperCommand::ready_timeout`, when a lookup child
//! dies without an answer, or when a lookup has no answer within
//! `HelperCommand::answer_timeout`. Lookups then use the folder build.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStdout};
use tokio::sync::{mpsc, oneshot};

/// The program and arguments that start a helper, and how long to wait
/// for it.
#[derive(Debug, Clone)]
pub struct HelperCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// How long the helper may take to say it is ready.
    pub ready_timeout: Duration,
    /// How long a lookup may go without an answer.
    pub answer_timeout: Duration,
}

impl HelperCommand {
    /// A helper command with the usual waits: 20 s to be ready, 120 s for
    /// an answer. A lookup takes 5–15 s, and 30 s or more while a Video
    /// plays on a target Mac.
    pub fn new(program: impl Into<PathBuf>, args: Vec<OsString>) -> HelperCommand {
        HelperCommand {
            program: program.into(),
            args,
            ready_timeout: Duration::from_secs(20),
            answer_timeout: Duration::from_secs(120),
        }
    }
}

/// Why a lookup in the helper gave no JSON.
#[derive(Debug, Clone)]
pub enum HelperError {
    /// yt-dlp failed in the child, with yt-dlp's error. The folder build
    /// would fail the same way.
    Lookup(String),
    /// The helper is gone, with the reason. This and every later lookup
    /// should use the folder build.
    Gone(String),
}

type Answer = Result<String, HelperError>;

/// Something the helper wants in the debug log file, such as a cookie
/// read. `warn` is set when something failed.
#[derive(Debug, Clone)]
pub struct Note {
    pub warn: bool,
    pub text: String,
}

/// What the helper's client and its requests share.
struct Shared {
    /// The helper's stdin. Lines are short and the helper reads at once,
    /// so a plain write does not block. `None` once closed.
    stdin: Mutex<Option<std::fs::File>>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Answer>>>,
    gone: Mutex<Option<String>>,
    answer_timeout: Duration,
}

impl Shared {
    fn send(&self, msg: serde_json::Value) {
        if let Some(stdin) = self.stdin.lock().unwrap().as_mut() {
            let _ = stdin.write_all(format!("{msg}\n").as_bytes());
        }
    }

    fn gone(&self) -> Option<String> {
        self.gone.lock().unwrap().clone()
    }

    /// Give up on the helper for the rest of the run: every waiting lookup
    /// gets `Gone`, and its stdin closes, so it kills its children and
    /// exits. The first reason sticks.
    fn give_up(&self, reason: String) {
        let mut pending = self.pending.lock().unwrap();
        let reason = self.gone.lock().unwrap().get_or_insert(reason).clone();
        for (_, tx) in pending.drain() {
            let _ = tx.send(Err(HelperError::Gone(reason.clone())));
        }
        drop(pending);
        self.stdin.lock().unwrap().take();
    }

    fn cancel(&self, id: u64) {
        if self.pending.lock().unwrap().remove(&id).is_some() {
            self.send(serde_json::json!({"cancel": id}));
        }
    }
}

/// A running helper. Dropping it closes the helper's stdin, so it kills its
/// children and exits, and then kills it.
pub struct Helper {
    /// yt-dlp's version in the helper.
    pub version: String,
    shared: Arc<Shared>,
    next_id: AtomicU64,
    notes: Mutex<Option<mpsc::UnboundedReceiver<Note>>>,
    _child: Child,
}

impl Drop for Helper {
    fn drop(&mut self) {
        // `_child`'s kill_on_drop follows; the children die either way.
        self.shared.stdin.lock().unwrap().take();
    }
}

impl Helper {
    /// Start the helper and wait until it has imported yt-dlp and read the
    /// cookies. Fails with the reason when it can't start or is not ready
    /// in time.
    pub async fn start(cmd: &HelperCommand, path: &std::ffi::OsStr) -> Result<Helper, String> {
        if !cmd.program.exists() {
            return Err(format!("no helper Python at {}", cmd.program.display()));
        }
        let mut child = tokio::process::Command::new(&cmd.program)
            .args(&cmd.args)
            .env("PATH", path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("starting {}: {e}", cmd.program.display()))?;
        let stdin = child.stdin.take().unwrap().into_owned_fd().map_err(|e| format!("helper stdin: {e}"))?;
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let stderr_tail = Arc::new(Mutex::new(Vec::<String>::new()));
        tokio::spawn(keep_stderr_tail(child.stderr.take().unwrap(), stderr_tail.clone()));

        let mut ready = String::new();
        let read = tokio::time::timeout(cmd.ready_timeout, stdout.read_line(&mut ready)).await;
        let version = match read {
            Err(_) => {
                let _ = child.start_kill();
                return Err(format!("the helper was not ready in {} s", cmd.ready_timeout.as_secs()));
            }
            Ok(read) => match (read, serde_json::from_str::<serde_json::Value>(&ready)) {
                (Ok(n), Ok(v)) if n > 0 && v["ready"] == true => v["yt_dlp"].as_str().unwrap_or("?").to_string(),
                _ => {
                    // Give stderr a moment to arrive: it explains the exit.
                    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    return Err(exit_reason(&stderr_tail, "the helper exited before it was ready"));
                }
            },
        };

        let shared = Arc::new(Shared {
            stdin: Mutex::new(Some(std::fs::File::from(stdin))),
            pending: Mutex::default(),
            gone: Mutex::default(),
            answer_timeout: cmd.answer_timeout,
        });
        let (notes_tx, notes) = mpsc::unbounded_channel();
        tokio::spawn(read_answers(stdout, shared.clone(), stderr_tail, notes_tx));
        Ok(Helper { version, shared, next_id: AtomicU64::new(1), notes: Mutex::new(Some(notes)), _child: child })
    }

    /// The helper's notes, from its start on. Only the first call gets them.
    pub fn take_notes(&self) -> Option<mpsc::UnboundedReceiver<Note>> {
        self.notes.lock().unwrap().take()
    }

    /// Why the helper is gone, once it is.
    pub fn gone(&self) -> Option<String> {
        self.shared.gone()
    }

    /// Ask for one Video's `-J` JSON. `clients` is yt-dlp's
    /// `youtube:player_client` value, or `None` for its default clients.
    /// Dropping the returned `Request` before it answers cancels it.
    pub fn lookup(&self, video_id: &str, prefetch: bool, clients: Option<&str>) -> Request {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        // Insert under the lock that `give_up` takes, so a request can't
        // slip in after the helper is gone and wait for ever.
        {
            let mut pending = self.shared.pending.lock().unwrap();
            if let Some(reason) = self.gone() {
                let _ = tx.send(Err(HelperError::Gone(reason)));
            } else {
                pending.insert(id, tx);
                let mut msg = serde_json::json!({"id": id, "video": video_id, "prefetch": prefetch});
                if let Some(c) = clients {
                    msg["clients"] = c.into();
                }
                self.shared.send(msg);
            }
        }
        Request { id, answer: Some(rx), shared: self.shared.clone() }
    }
}

/// One lookup in the helper. Await `answer`; drop it to cancel.
pub struct Request {
    id: u64,
    answer: Option<oneshot::Receiver<Answer>>,
    shared: Arc<Shared>,
}

impl Request {
    /// The `-J` JSON, or why there is none. No answer in time gives up on
    /// the helper, as a child that hangs this long is as good as dead.
    pub async fn answer(mut self) -> Answer {
        // Keep `answer` set while waiting, so dropping this future cancels.
        let waited = tokio::time::timeout(self.shared.answer_timeout, self.answer.as_mut().unwrap()).await;
        self.answer = None;
        match waited {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err(HelperError::Gone(self.shared.gone().unwrap_or_else(|| "the helper is gone".into()))),
            Err(_) => {
                let reason = format!("a lookup had no answer in {} s", self.shared.answer_timeout.as_secs());
                self.shared.give_up(reason);
                Err(HelperError::Gone(self.shared.gone().unwrap_or_default()))
            }
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // Still waiting: the caller gave up on it (a cancelled Prefetch, a
        // lost race), so the helper kills its child.
        if self.answer.is_some() {
            self.shared.cancel(self.id);
        }
    }
}

async fn read_answers(
    mut stdout: BufReader<ChildStdout>,
    shared: Arc<Shared>,
    stderr_tail: Arc<Mutex<Vec<String>>>,
    notes: mpsc::UnboundedSender<Note>,
) {
    let reason = loop {
        let mut line = String::new();
        match stdout.read_line(&mut line).await {
            Ok(0) | Err(_) => break None,
            Ok(_) => {}
        }
        let Ok(head) = serde_json::from_str::<serde_json::Value>(&line) else {
            break Some(format!("the helper said {:?}", line.trim()));
        };
        for (key, warn) in [("log", false), ("warn", true)] {
            if let Some(text) = head[key].as_str() {
                let _ = notes.send(Note { warn, text: text.to_string() });
            }
        }
        let Some(id) = head["id"].as_u64() else { continue };
        // A child that died unasked may have hit a bug in the helper or a
        // crash in yt-dlp's native code: stop trusting the helper.
        if let Some(why) = head["died"].as_str() {
            break Some(format!("a lookup child died: {why}"));
        }
        let answer = if let Some(n) = head["bytes"].as_u64() {
            let mut body = vec![0; n as usize];
            if stdout.read_exact(&mut body).await.is_err() {
                break None;
            }
            Ok(String::from_utf8_lossy(&body).into_owned())
        } else {
            Err(HelperError::Lookup(head["error"].as_str().unwrap_or("lookup failed").to_string()))
        };
        if let Some(tx) = shared.pending.lock().unwrap().remove(&id) {
            let _ = tx.send(answer);
        }
    };
    let reason = match reason {
        Some(reason) => reason,
        None => {
            // Let stderr catch up: its last line says why the helper exited.
            tokio::time::sleep(Duration::from_millis(50)).await;
            exit_reason(&stderr_tail, "the helper exited")
        }
    };
    shared.give_up(reason);
}

/// Keep the helper's last few stderr lines, which explain an exit.
async fn keep_stderr_tail(stderr: tokio::process::ChildStderr, tail: Arc<Mutex<Vec<String>>>) {
    let mut lines = BufReader::new(stderr).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let mut tail = tail.lock().unwrap();
        tail.push(line);
        if tail.len() > 5 {
            tail.remove(0);
        }
    }
}

fn exit_reason(tail: &Mutex<Vec<String>>, what: &str) -> String {
    match tail.lock().unwrap().iter().rev().find(|l| !l.trim().is_empty()) {
        Some(last) => format!("{what}: {}", last.trim()),
        None => what.to_string(),
    }
}
