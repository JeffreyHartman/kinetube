//! The lookup helper client against a fake helper script over real pipes,
//! and its fallback to a fake folder-build yt-dlp.

use std::path::{Path, PathBuf};
use std::time::Duration;
use kinetube::helper::Note;
use kinetube::ytdlp::{Finished, HelperCommand, Priority, Via, YtDlp};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/video_full.json");

/// A stand-in for the helper. It says it is ready, appends every line it
/// reads to `received`, and then, by `mode`:
/// - `answer`: answers each lookup with the fixture JSON.
/// - `exit`: exits on the first lookup without answering.
/// - `hang`: never answers.
/// - `race`: answers a normal-priority lookup and never a Prefetch.
/// - `embed`: refuses a lookup that asks clients as embed-disabled, and
///   answers one with yt-dlp's default clients.
/// - `slow-start`: is ready only after 30 s.
/// - `prefetch-fails`: fails a Prefetch at once, answers a normal-priority
///   lookup after 0.3 s.
/// - `fail`: fails every lookup.
const FAKE_HELPER: &str = r#"#!/usr/bin/env python3
import json, sys, time
received, mode, fixture = sys.argv[1], sys.argv[2], sys.argv[3]
if mode == "slow-start":
    time.sleep(30)
print(json.dumps({"ready": True, "yt_dlp": "fake"}), flush=True)
for line in sys.stdin:
    with open(received, "a") as f:
        f.write(line)
    msg = json.loads(line)
    if "cancel" in msg:
        continue
    if mode == "exit":
        print("helper broke", file=sys.stderr, flush=True)
        sys.exit(1)
    if mode == "embed" and "clients" in msg:
        print(json.dumps({"id": msg["id"], "error": "[youtube] MeJVWBSsPAY: Video unavailable. "
                          "Playback on other websites has been disabled by the video owner"}), flush=True)
        continue
    if mode == "race" and msg["prefetch"]:
        continue
    if mode == "fail" or (mode == "prefetch-fails" and msg["prefetch"]):
        print(json.dumps({"id": msg["id"], "error": "the lookup broke"}), flush=True)
        continue
    if mode == "prefetch-fails":
        time.sleep(0.3)
    if mode in ("answer", "embed", "race", "prefetch-fails"):
        body = open(fixture, "rb").read()
        sys.stdout.write(json.dumps({"id": msg["id"], "bytes": len(body)}) + "\n")
        sys.stdout.flush()
        sys.stdout.buffer.write(body)
        sys.stdout.buffer.flush()
"#;

/// A stand-in for the folder build: notes each run, prints the fixture
/// after 0.3 s. Once `slow_prefetch` is called, a run at a nice value other
/// than its parent's (a Prefetch) notes its pid and never finishes. The test process
/// is not always at nice 0: ananicy-cpp starts Linux desktop shells at -4.
const FAKE_YTDLP: &str = r#"#!/bin/sh
echo run >> "$KINE_FAKE_RUNS"
if [ -e "$KINE_FAKE_RUNS.slow-prefetch" ] && [ "$(ps -o nice= -p $$)" != "$(ps -o nice= -p $PPID)" ]; then
    echo $$ > "$KINE_FAKE_RUNS.slow"
    exec sleep 30
fi
sleep 0.3
cat "$KINE_FAKE_FIXTURE"
"#;

struct Fake {
    dir: tempfile::TempDir,
}

impl Fake {
    fn new() -> Fake {
        let fake = Fake { dir: tempfile::tempdir().unwrap() };
        write_script(&fake.path("helper"), FAKE_HELPER);
        write_script(&fake.path("yt-dlp"), &FAKE_YTDLP.replace(
            "$KINE_FAKE_RUNS", &fake.path("runs").display().to_string(),
        ).replace("$KINE_FAKE_FIXTURE", FIXTURE));
        fake
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// yt-dlp settings that use the fake helper in `mode`.
    fn ytdlp(&self, mode: &str) -> YtDlp {
        self.ytdlp_with(self.helper(mode))
    }

    fn helper(&self, mode: &str) -> HelperCommand {
        HelperCommand::new(self.path("helper"), vec![self.path("received").into(), mode.into(), FIXTURE.into()])
    }

    fn ytdlp_with(&self, helper: HelperCommand) -> YtDlp {
        YtDlp::new(self.path("yt-dlp"), "firefox".into(), Some(helper))
    }

    /// The lines the fake helper read, parsed.
    fn received(&self) -> Vec<serde_json::Value> {
        std::fs::read_to_string(self.path("received"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// Make the fake folder build hang on a Prefetch.
    fn slow_prefetch(&self) {
        std::fs::write(self.path("runs.slow-prefetch"), "").unwrap();
    }

    /// How many times the fake folder build ran.
    fn folder_runs(&self) -> usize {
        std::fs::read_to_string(self.path("runs")).unwrap_or_default().lines().count()
    }
}

fn write_script(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[tokio::test]
async fn a_lookup_through_the_helper_returns_the_parsed_streams() {
    let fake = Fake::new();
    let y = fake.ytdlp("answer");
    let outcome = y.look_up("6vFeAxg0ixY", Priority::Normal).await;
    let resolved = outcome.result.unwrap();
    assert_eq!(outcome.via, Via::Helper);
    assert_eq!(resolved.watch[0].url, "https://stream.test/96-1");
    assert_eq!(fake.folder_runs(), 0);
    let got = fake.received();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0]["video"], "6vFeAxg0ixY");
    assert_eq!(got[0]["prefetch"], false);
    assert_eq!(got[0]["clients"], "web_embedded,tv_samsung");
}

#[tokio::test]
async fn an_embed_disabled_video_is_asked_once_more_with_the_default_clients() {
    let fake = Fake::new();
    let y = fake.ytdlp("embed");
    let outcome = y.look_up("MeJVWBSsPAY", Priority::Normal).await;
    assert_eq!(outcome.via, Via::Helper);
    assert!(outcome.result.is_ok());
    let got = fake.received();
    assert_eq!(got.len(), 2);
    assert!(got[1].get("clients").is_none(), "{got:?}");
    assert_eq!(fake.folder_runs(), 0);
}

#[tokio::test]
async fn without_the_helper_a_lookup_runs_the_folder_build_and_says_why_once() {
    let fake = Fake::new();
    let y = fake.ytdlp_with(HelperCommand::new(fake.path("no-venv/bin/python"), vec![]));
    let first = y.look_up("6vFeAxg0ixY", Priority::Normal).await;
    assert_eq!(first.via, Via::Folder);
    assert_eq!(first.result.unwrap().watch[0].url, "https://stream.test/96-1");
    assert!(first.no_helper_reason.unwrap().contains("no-venv"));
    let second = y.look_up("6vFeAxg0ixY", Priority::Low).await;
    assert_eq!(second.via, Via::Folder);
    assert!(second.no_helper_reason.is_none(), "the reason is told once");
    assert_eq!(fake.folder_runs(), 2);
}

#[tokio::test]
async fn a_helper_that_exits_mid_lookup_falls_back_for_the_rest_of_the_run() {
    let fake = Fake::new();
    let y = fake.ytdlp("exit");
    let first = y.look_up("6vFeAxg0ixY", Priority::Normal).await;
    assert_eq!(first.via, Via::Folder);
    assert!(first.result.is_ok());
    assert!(first.no_helper_reason.unwrap().contains("helper broke"), "the reason is the helper's last words");
    let second = y.look_up("dQw4w9WgXcQ", Priority::Normal).await;
    assert_eq!(second.via, Via::Folder);
    assert!(second.result.is_ok());
    assert_eq!(fake.received().len(), 1, "the second lookup skips the helper");
    assert_eq!(fake.folder_runs(), 2);
}

/// A Prefetch is cancelled by dropping its lookup (main.rs aborts its task).
#[tokio::test]
async fn a_cancelled_prefetch_sends_a_cancel() {
    let fake = Fake::new();
    let y = fake.ytdlp("hang");
    let task = tokio::spawn({
        let y = y.clone();
        async move { y.prefetch("6vFeAxg0ixY").await }
    });
    let asked = wait_for(|| fake.received().len() == 1).await;
    assert!(asked, "the helper got the Prefetch");
    let got = fake.received();
    assert_eq!(got[0]["prefetch"], true);
    task.abort();
    let cancelled = wait_for(|| fake.received().len() == 2).await;
    assert!(cancelled, "the helper got a cancel");
    assert_eq!(fake.received()[1], serde_json::json!({"cancel": got[0]["id"]}));
    assert_eq!(fake.folder_runs(), 0);
}

/// A play that waits for a running Prefetch races a normal-priority lookup
/// against it. The first answer wins and the other lookup is cancelled.
#[tokio::test]
async fn in_a_race_the_first_answer_wins_and_the_other_lookup_is_cancelled() {
    let fake = Fake::new();
    let y = fake.ytdlp("race");
    let prefetch = y.look_up("6vFeAxg0ixY", Priority::Low);
    let outcome = y.race("6vFeAxg0ixY", prefetch).await;
    assert_eq!(outcome.via, Via::Helper);
    assert_eq!(outcome.priority, Priority::Normal, "the play lookup won");
    assert_eq!(outcome.result.unwrap().watch[0].url, "https://stream.test/96-1");
    assert!(wait_for(|| fake.received().len() == 3).await, "{:?}", fake.received());
    let got = fake.received();
    let prefetch = got.iter().find(|m| m["prefetch"] == true).expect("the Prefetch was asked");
    assert!(got.iter().any(|m| m["prefetch"] == false), "the play lookup was asked");
    assert_eq!(got[2], serde_json::json!({"cancel": prefetch["id"]}), "the Prefetch is cancelled");
}

#[tokio::test]
async fn a_race_on_the_folder_build_kills_the_losing_process() {
    let fake = Fake::new();
    fake.slow_prefetch();
    let y = fake.ytdlp_with(HelperCommand::new(fake.path("no-venv/bin/python"), vec![]));
    let prefetch = y.look_up("6vFeAxg0ixY", Priority::Low);
    let outcome = y.race("6vFeAxg0ixY", prefetch).await;
    assert_eq!(outcome.via, Via::Folder);
    assert_eq!(outcome.priority, Priority::Normal);
    assert!(outcome.result.is_ok());
    assert_eq!(fake.folder_runs(), 2);
    let pid = std::fs::read_to_string(fake.path("runs.slow")).unwrap().trim().to_string();
    let killed = wait_for(|| {
        let stat = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid]).output().unwrap();
        let stat = String::from_utf8_lossy(&stat.stdout);
        stat.trim().is_empty() || stat.starts_with('Z')
    })
    .await;
    assert!(killed, "the losing Prefetch's yt-dlp is killed");
}

#[tokio::test]
async fn in_a_race_a_failed_first_answer_waits_for_the_other() {
    let fake = Fake::new();
    let y = fake.ytdlp("prefetch-fails");
    let prefetch = y.look_up("6vFeAxg0ixY", Priority::Low);
    let outcome = y.race("6vFeAxg0ixY", prefetch).await;
    assert_eq!(outcome.priority, Priority::Normal);
    assert!(outcome.result.is_ok(), "{:?}", outcome.result.err());
}

#[tokio::test]
async fn a_race_fails_only_when_both_lookups_fail() {
    let fake = Fake::new();
    let y = fake.ytdlp("fail");
    let prefetch = y.look_up("6vFeAxg0ixY", Priority::Low);
    let outcome = y.race("6vFeAxg0ixY", prefetch).await;
    assert!(outcome.result.unwrap_err().to_string().contains("broke"));
    assert_eq!(fake.received().len(), 2, "both lookups ran to the end, none was cancelled");
}

#[tokio::test]
async fn a_helper_not_ready_in_time_is_given_up_for_the_folder_build() {
    let fake = Fake::new();
    let mut cmd = fake.helper("slow-start");
    cmd.ready_timeout = Duration::from_millis(500);
    let y = fake.ytdlp_with(cmd);
    let asked = std::time::Instant::now();
    let outcome = y.look_up("6vFeAxg0ixY", Priority::Normal).await;
    assert!(asked.elapsed() < Duration::from_secs(10), "waited {:?}", asked.elapsed());
    assert_eq!(outcome.via, Via::Folder);
    assert!(outcome.result.is_ok());
    assert!(outcome.no_helper_reason.unwrap().contains("not ready"));
}

#[tokio::test]
async fn a_lookup_with_no_answer_in_time_gives_up_the_helper() {
    let fake = Fake::new();
    let mut cmd = fake.helper("hang");
    cmd.answer_timeout = Duration::from_millis(500);
    let y = fake.ytdlp_with(cmd);
    let first = y.look_up("6vFeAxg0ixY", Priority::Normal).await;
    assert_eq!(first.via, Via::Folder);
    assert!(first.result.is_ok());
    assert!(first.no_helper_reason.unwrap().contains("no answer"));
    let second = y.look_up("dQw4w9WgXcQ", Priority::Normal).await;
    assert_eq!(second.via, Via::Folder);
    assert!(second.no_helper_reason.is_none(), "the reason is told once");
    assert_eq!(fake.received().len(), 1, "the second lookup skips the helper");
}

// A lookup in main.rs waits for one of the lookup slots first.

/// Run a Prefetch through `slots` in a task. Send on the returned sender
/// when a play waits for it.
fn prefetch_in_slot(
    y: &YtDlp,
    slots: &std::sync::Arc<tokio::sync::Semaphore>,
) -> (tokio::sync::oneshot::Sender<()>, tokio::task::JoinHandle<Finished>) {
    let (play, wait) = tokio::sync::oneshot::channel();
    let (y, slots) = (y.clone(), slots.clone());
    let task = tokio::spawn(async move {
        y.look_up_in_slot("6vFeAxg0ixY", Priority::Low, &slots, Some(wait), |_| {}).await
    });
    (play, task)
}

#[tokio::test]
async fn a_play_for_a_prefetch_still_waiting_for_a_slot_takes_its_place() {
    let fake = Fake::new();
    let y = fake.ytdlp("answer");
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    let (play, task) = prefetch_in_slot(&y, &slots);
    tokio::time::sleep(Duration::from_millis(200)).await;
    play.send(()).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(fake.received().is_empty(), "the play lookup waits for a slot too");
    slots.add_permits(1);
    let finished = task.await.unwrap();
    assert!(!finished.raced);
    assert_eq!(finished.outcome.priority, Priority::Normal);
    assert!(finished.outcome.result.is_ok());
    let got = fake.received();
    assert_eq!(got.len(), 1, "one lookup, at normal priority: {got:?}");
    assert_eq!(got[0]["prefetch"], false);
}

#[tokio::test]
async fn a_play_for_a_prefetch_holding_a_slot_races_it_without_another_slot() {
    let fake = Fake::new();
    let y = fake.ytdlp("race");
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    let (play, task) = prefetch_in_slot(&y, &slots);
    assert!(wait_for(|| fake.received().len() == 1).await, "the Prefetch started");
    play.send(()).unwrap();
    let finished = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the play lookup waited for a slot")
        .unwrap();
    assert!(finished.raced);
    assert_eq!(finished.outcome.priority, Priority::Normal, "the play lookup won");
}

#[tokio::test]
async fn a_lookups_time_counts_from_when_it_gets_a_slot() {
    let fake = Fake::new();
    let y = fake.ytdlp("answer");
    y.start_helper().await.unwrap(); // as kine does at launch
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    let (_play, task) = prefetch_in_slot(&y, &slots);
    tokio::time::sleep(Duration::from_secs(1)).await;
    slots.add_permits(1);
    let finished = task.await.unwrap();
    assert!(finished.outcome.result.is_ok());
    assert!(finished.secs < 0.8, "{} s includes the wait for a slot", finished.secs);
}

/// Poll `done` for up to 5 s.
async fn wait_for(done: impl Fn() -> bool) -> bool {
    for _ in 0..100 {
        if done() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

// The real helper script, run on python3 with a fake `yt_dlp` package in
// place of the venv's. The fake reads its "browser cookies" from the file
// `cookie` (the word `fail` makes the read fail), after sleeping for the
// seconds in `delay`, and a lookup answers with the SID cookie it was given.
// Video `hangforever` starts a child and hangs; `crashcrash1` kills its own
// lookup child. A lookup solves the JS challenge through the fake EJS
// module, when `RealScript` writes one.

const FAKE_YT_DLP: &str = r#"
import functools, http.cookiejar, os, signal, subprocess, time
from . import version

DIR = os.environ["KINE_FAKE_DIR"]

class _Parsed:
    ydl_opts = {}

def parse_options(argv):
    return _Parsed()

def _read_cookies():
    try:
        time.sleep(float(open(os.path.join(DIR, "delay")).read()))
    except FileNotFoundError:
        pass
    value = open(os.path.join(DIR, "cookie")).read().strip()
    if value == "fail":
        raise OSError("Safari cookies are locked")
    jar = http.cookiejar.CookieJar()
    jar.set_cookie(http.cookiejar.Cookie(
        0, "SID", value, None, False, ".youtube.com", True, True, "/", False,
        True, None, False, None, None, {}))
    return jar

class YoutubeDL:
    def __init__(self, opts):
        self.params = dict(opts)

    @functools.cached_property
    def cookiejar(self):
        return _read_cookies()

    def extract_info(self, url, download=False):
        video = url[-11:]
        if video == "hangforever":
            # Like a lookup running deno: a child of its own, then a wait.
            sub = subprocess.Popen(["sleep", "60"])
            with open(os.path.join(DIR, "pids.part"), "w") as f:
                f.write(f"{os.getpid()} {sub.pid} {os.getppid()}")
            os.rename(os.path.join(DIR, "pids.part"), os.path.join(DIR, "pids"))
            time.sleep(60)
        if video == "crashcrash1":
            os.kill(os.getpid(), signal.SIGKILL)
        try:
            from .extractor.youtube.jsc._builtin.ejs import EJSBaseJCP
        except ImportError:
            pass
        else:
            solve = getattr(EJSBaseJCP, "_real_bulk_solve", None)
            if solve:
                list(solve(EJSBaseJCP(), []))
        return {"id": video, "sid": [c.value for c in self.cookiejar][0]}

    def sanitize_info(self, info):
        return info
"#;

struct RealScript {
    dir: tempfile::TempDir,
    helper: kinetube::helper::Helper,
}

/// yt-dlp's EJS challenge provider, as the helper patches it.
const FAKE_EJS: &str = "class EJSBaseJCP:\n    def _real_bulk_solve(self, requests):\n        yield from ()\n";

/// The same, after a yt-dlp release renamed the method.
const RENAMED_EJS: &str = "class EJSBaseJCP:\n    def _solve_all(self, requests):\n        yield from ()\n";

/// A temp folder with the fake `yt_dlp` package (with `ejs` as its EJS
/// module, if given) and browser cookie `cookie`, and the command that runs
/// the real helper script on it. The folder is also `XDG_CACHE_HOME`.
fn real_script(cookie: &str, ejs: Option<&str>) -> (tempfile::TempDir, HelperCommand) {
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path().join("yt_dlp");
    std::fs::create_dir(&pkg).unwrap();
    std::fs::write(pkg.join("__init__.py"), FAKE_YT_DLP).unwrap();
    std::fs::write(pkg.join("version.py"), "__version__ = 'fake'\n").unwrap();
    if let Some(ejs) = ejs {
        let mut at = pkg.clone();
        for part in ["extractor", "youtube", "jsc", "_builtin"] {
            at = at.join(part);
            std::fs::create_dir(&at).unwrap();
            std::fs::write(at.join("__init__.py"), "").unwrap();
        }
        std::fs::write(at.join("ejs.py"), ejs).unwrap();
    }
    std::fs::write(dir.path().join("cookie"), cookie).unwrap();
    let python = dir.path().join("python");
    let d = dir.path().display();
    write_script(&python, &format!(
        "#!/bin/sh\nexport PYTHONPATH='{d}' KINE_FAKE_DIR='{d}' XDG_CACHE_HOME='{d}'\nexec python3 \"$@\"\n"
    ));
    let cmd = HelperCommand::new(
        python,
        vec!["-c".into(), kinetube::ytdlp::HELPER_SCRIPT.into(), "safari".into()],
    );
    (dir, cmd)
}

impl RealScript {
    /// Start the real helper script with browser cookie `cookie`.
    async fn start(cookie: &str) -> RealScript {
        RealScript::start_with(cookie, None).await
    }

    async fn start_with(cookie: &str, ejs: Option<&str>) -> RealScript {
        let (dir, cmd) = real_script(cookie, ejs);
        let path = std::env::var_os("PATH").unwrap();
        let helper = kinetube::helper::Helper::start(&cmd, &path).await.unwrap();
        RealScript { dir, helper }
    }

    /// The browser's cookie from now on, read after `delay` seconds.
    fn browser_has(&self, cookie: &str, delay: f32) {
        std::fs::write(self.dir.path().join("delay"), delay.to_string()).unwrap();
        std::fs::write(self.dir.path().join("cookie"), cookie).unwrap();
    }

    /// The SID cookie a lookup ran with.
    async fn lookup_cookie(&self) -> String {
        let json = self.helper.lookup("6vFeAxg0ixY", false, None).answer().await.unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        v["sid"].as_str().unwrap().to_string()
    }

    /// The pids of a `hangforever` lookup: its child, the child's own
    /// child (deno's stand-in) and the helper, once the lookup runs.
    async fn hanging_pids(&self) -> [String; 3] {
        let path = self.dir.path().join("pids");
        assert!(wait_for(|| path.exists()).await, "the hanging lookup never started");
        let text = std::fs::read_to_string(path).unwrap();
        let pids: Vec<String> = text.split_whitespace().map(String::from).collect();
        [pids[0].clone(), pids[1].clone(), pids[2].clone()]
    }
}

/// Whether a process has exited (it may linger as a zombie).
fn is_gone(pid: &str) -> bool {
    let stat = std::process::Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap();
    let stat = String::from_utf8_lossy(&stat.stdout);
    stat.trim().is_empty() || stat.starts_with('Z')
}

#[tokio::test]
async fn a_lookup_child_and_what_it_started_die_with_a_killed_helper() {
    let h = RealScript::start("old").await;
    let _lookup = h.helper.lookup("hangforever", false, None);
    let [child, deno, helper] = h.hanging_pids().await;
    std::process::Command::new("kill").args(["-KILL", &helper]).status().unwrap();
    assert!(wait_for(|| is_gone(&child) && is_gone(&deno)).await, "the lookup child or its child outlived the helper");
}

/// The next note the helper sends, within 5 s.
async fn next_note(notes: &mut tokio::sync::mpsc::UnboundedReceiver<Note>) -> Note {
    tokio::time::timeout(Duration::from_secs(5), notes.recv()).await.unwrap().unwrap()
}

#[tokio::test]
async fn the_helper_reads_the_cookies_again_after_a_lookup_for_the_next_one() {
    let h = RealScript::start("old").await;
    let mut notes = h.helper.take_notes().unwrap();
    h.browser_has("new", 0.0);
    assert_eq!(h.lookup_cookie().await, "old", "a lookup does not read the cookies itself");
    let note = next_note(&mut notes).await;
    assert!(!note.warn, "{note:?}");
    assert!(note.text.contains("cookies read again"), "{note:?}");
    assert_eq!(h.lookup_cookie().await, "new");
}

#[tokio::test]
async fn a_lookup_asked_during_a_cookie_read_does_not_wait_for_it() {
    let h = RealScript::start("old").await;
    let mut notes = h.helper.take_notes().unwrap();
    h.browser_has("new", 3.0);
    assert_eq!(h.lookup_cookie().await, "old");
    let asked = std::time::Instant::now();
    assert_eq!(h.lookup_cookie().await, "old", "it runs with the cookies the helper has");
    assert!(asked.elapsed() < Duration::from_millis(1500), "waited {:?} for the cookie read", asked.elapsed());
    let note = next_note(&mut notes).await;
    assert!(note.text.contains("cookies read again"), "{note:?}");
    assert_eq!(h.lookup_cookie().await, "new");
}

#[tokio::test]
async fn a_failed_cookie_read_keeps_the_old_cookies_and_the_helper() {
    let h = RealScript::start("old").await;
    let mut notes = h.helper.take_notes().unwrap();
    h.browser_has("fail", 0.0);
    assert_eq!(h.lookup_cookie().await, "old");
    let note = next_note(&mut notes).await;
    assert!(note.warn, "{note:?}");
    assert!(note.text.contains("Safari cookies are locked"), "{note:?}");
    assert_eq!(h.lookup_cookie().await, "old");
    assert!(h.helper.gone().is_none());
}

#[tokio::test]
async fn the_helper_reads_the_cookies_again_after_a_cancelled_lookup_too() {
    let h = RealScript::start("old").await;
    let mut notes = h.helper.take_notes().unwrap();
    let lookup = h.helper.lookup("hangforever", false, None);
    let [child, _, _] = h.hanging_pids().await;
    h.browser_has("new", 0.0);
    drop(lookup);
    assert!(wait_for(|| is_gone(&child)).await, "the cancelled child was killed");
    let note = next_note(&mut notes).await;
    assert!(note.text.contains("cookies read again"), "{note:?}");
    assert_eq!(h.lookup_cookie().await, "new");
}

#[tokio::test]
async fn a_lookup_child_that_dies_unasked_falls_back_and_gives_up_the_helper() {
    let fake = Fake::new();
    let (_dir, cmd) = real_script("old", None);
    let y = fake.ytdlp_with(cmd);
    let first = y.look_up("crashcrash1", Priority::Normal).await;
    assert_eq!(first.via, Via::Folder);
    assert!(first.result.is_ok());
    let reason = first.no_helper_reason.unwrap();
    assert!(reason.contains("signal 9"), "{reason}");
    let second = y.look_up("6vFeAxg0ixY", Priority::Normal).await;
    assert_eq!(second.via, Via::Folder, "the helper is given up for the rest of the run");
    assert!(second.no_helper_reason.is_none(), "the reason is told once");
    assert_eq!(fake.folder_runs(), 2);
}

#[tokio::test]
async fn the_js_challenge_time_comes_as_a_note_not_a_file_write() {
    let h = RealScript::start_with("old", Some(FAKE_EJS)).await;
    let mut notes = h.helper.take_notes().unwrap();
    h.lookup_cookie().await;
    let note = next_note(&mut notes).await;
    assert!(note.text.contains("helper 6vFeAxg0ixY: JS challenge"), "{note:?}");
    assert!(!h.dir.path().join("kinetube").exists(), "the helper wrote kine's log file");
}

#[tokio::test]
async fn a_renamed_js_challenge_method_does_not_stop_the_helper() {
    let h = RealScript::start_with("old", Some(RENAMED_EJS)).await;
    assert_eq!(h.lookup_cookie().await, "old");
}
