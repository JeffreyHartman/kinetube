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
//! cancel    kine   → {"cancel": 7}      (no answer; the child is killed)
//! note      helper → {"log": "<text>"} or {"warn": "<text>"}, for the debug log
//! ```
//!
//! After each answered lookup the helper reads the browser cookies again in
//! a forked child of its own, so the next lookup gets current ones and no
//! lookup waits for the read. It notes each read. A failed read keeps the
//! old cookies.
//!
//! `clients` is left out for yt-dlp's default clients. A Prefetch child runs
//! at nice 10. Answers come in the order lookups finish, not the order they
//! were asked.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdout};
use tokio::sync::{mpsc, oneshot};

/// The program and arguments that start a helper.
#[derive(Debug, Clone)]
pub struct HelperCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

/// Why a lookup in the helper gave no JSON.
#[derive(Debug, Clone)]
pub enum HelperError {
    /// yt-dlp failed in the child, with yt-dlp's error. The folder build
    /// would fail the same way.
    Lookup(String),
    /// The helper is gone (exited, or its pipes broke), with the reason.
    /// This and every later lookup should use the folder build.
    Gone(String),
    /// `Helper::cancel` cancelled it.
    Cancelled,
}

type Answer = Result<String, HelperError>;
type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Answer>>>>;

/// Something the helper wants in the debug log file, such as a cookie
/// read. `warn` is set when something failed.
#[derive(Debug, Clone)]
pub struct Note {
    pub warn: bool,
    pub text: String,
}

/// A running helper. Dropping it kills the helper and its children close
/// with it, as the helper exits when its stdin closes.
pub struct Helper {
    /// yt-dlp's version in the helper.
    pub version: String,
    lines: mpsc::UnboundedSender<String>,
    pending: Pending,
    gone: Arc<Mutex<Option<String>>>,
    next_id: AtomicU64,
    notes: Mutex<Option<mpsc::UnboundedReceiver<Note>>>,
    _child: Child,
}

impl Helper {
    /// Start the helper and wait until it has imported yt-dlp and read the
    /// cookies. Fails with the reason when it can't start.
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
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let stderr_tail = Arc::new(Mutex::new(Vec::<String>::new()));
        tokio::spawn(keep_stderr_tail(child.stderr.take().unwrap(), stderr_tail.clone()));

        let mut ready = String::new();
        let read = stdout.read_line(&mut ready).await;
        let version = match (read, serde_json::from_str::<serde_json::Value>(&ready)) {
            (Ok(n), Ok(v)) if n > 0 && v["ready"] == true => {
                v["yt_dlp"].as_str().unwrap_or("?").to_string()
            }
            _ => {
                // Give stderr a moment to arrive: it explains the exit.
                let _ = tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await;
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                return Err(exit_reason(&stderr_tail, "the helper exited before it was ready"));
            }
        };

        let (lines, mut rx) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
        });
        let pending: Pending = Arc::default();
        let gone = Arc::new(Mutex::new(None));
        let (notes_tx, notes) = mpsc::unbounded_channel();
        tokio::spawn(read_answers(stdout, pending.clone(), gone.clone(), stderr_tail, notes_tx));
        Ok(Helper {
            version,
            lines,
            pending,
            gone,
            next_id: AtomicU64::new(1),
            notes: Mutex::new(Some(notes)),
            _child: child,
        })
    }

    /// The helper's notes, from its start on. Only the first call gets them.
    pub fn take_notes(&self) -> Option<mpsc::UnboundedReceiver<Note>> {
        self.notes.lock().unwrap().take()
    }

    /// Why the helper is gone, once it is.
    pub fn gone(&self) -> Option<String> {
        self.gone.lock().unwrap().clone()
    }

    /// Ask for one Video's `-J` JSON. `clients` is yt-dlp's
    /// `youtube:player_client` value, or `None` for its default clients.
    /// Dropping the returned `Request` before it answers cancels it.
    pub fn lookup(&self, video_id: &str, prefetch: bool, clients: Option<&str>) -> Request {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        // Insert under the lock that `read_answers` takes to mark the helper
        // gone, so a request can't slip in after the last answer and wait
        // for ever.
        {
            let mut pending = self.pending.lock().unwrap();
            if let Some(reason) = self.gone() {
                let _ = tx.send(Err(HelperError::Gone(reason)));
            } else {
                pending.insert(id, tx);
                let mut msg = serde_json::json!({"id": id, "video": video_id, "prefetch": prefetch});
                if let Some(c) = clients {
                    msg["clients"] = c.into();
                }
                let _ = self.lines.send(format!("{msg}\n"));
            }
        }
        Request { id, answer: Some(rx), lines: self.lines.clone(), pending: self.pending.clone() }
    }

    /// Cancel a lookup by its id: the helper kills its child. An id that has
    /// already answered is ignored.
    pub fn cancel(&self, id: u64) {
        cancel(&self.lines, &self.pending, id);
    }
}

fn cancel(lines: &mpsc::UnboundedSender<String>, pending: &Pending, id: u64) {
    if pending.lock().unwrap().remove(&id).is_some() {
        let _ = lines.send(format!("{}\n", serde_json::json!({"cancel": id})));
    }
}

/// One lookup in the helper. Await `answer`; drop it to cancel.
pub struct Request {
    id: u64,
    answer: Option<oneshot::Receiver<Answer>>,
    lines: mpsc::UnboundedSender<String>,
    pending: Pending,
}

impl Request {
    /// The id the helper knows this lookup by, for `Helper::cancel`.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The `-J` JSON, or why there is none.
    pub async fn answer(mut self) -> Answer {
        // Keep `answer` set while waiting, so dropping this future cancels.
        let answer = self.answer.as_mut().unwrap().await;
        self.answer = None;
        answer.unwrap_or(Err(HelperError::Cancelled))
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // Still waiting: the caller gave up on it (a cancelled Prefetch, a
        // lost race), so the helper kills its child.
        if self.answer.is_some() {
            cancel(&self.lines, &self.pending, self.id);
        }
    }
}

async fn read_answers(
    mut stdout: BufReader<ChildStdout>,
    pending: Pending,
    gone: Arc<Mutex<Option<String>>>,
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
        let answer = if let Some(n) = head["bytes"].as_u64() {
            let mut body = vec![0; n as usize];
            if stdout.read_exact(&mut body).await.is_err() {
                break None;
            }
            Ok(String::from_utf8_lossy(&body).into_owned())
        } else {
            Err(HelperError::Lookup(head["error"].as_str().unwrap_or("lookup failed").to_string()))
        };
        if let Some(tx) = pending.lock().unwrap().remove(&id) {
            let _ = tx.send(answer);
        }
    };
    // Let stderr catch up: its last line says why the helper exited.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let reason = reason.unwrap_or_else(|| exit_reason(&stderr_tail, "the helper exited"));
    let mut pending = pending.lock().unwrap();
    *gone.lock().unwrap() = Some(reason.clone());
    for (_, tx) in pending.drain() {
        let _ = tx.send(Err(HelperError::Gone(reason.clone())));
    }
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
