//! The lookup helper client against a fake helper script over real pipes,
//! and its fallback to a fake folder-build yt-dlp.

use std::path::{Path, PathBuf};
use std::time::Duration;
use kinetube::ytdlp::{HelperCommand, Priority, Via, YtDlp};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/video_full.json");

/// A stand-in for the helper. It says it is ready, appends every line it
/// reads to `received`, and then, by `mode`:
/// - `answer`: answers each lookup with the fixture JSON.
/// - `exit`: exits on the first lookup without answering.
/// - `hang`: never answers.
/// - `race`: answers a normal-priority lookup and never a Prefetch.
/// - `embed`: refuses a lookup that asks clients as embed-disabled, and
///   answers one with yt-dlp's default clients.
const FAKE_HELPER: &str = r#"#!/usr/bin/env python3
import json, sys
received, mode, fixture = sys.argv[1], sys.argv[2], sys.argv[3]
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
    if mode in ("answer", "embed", "race"):
        body = open(fixture, "rb").read()
        sys.stdout.write(json.dumps({"id": msg["id"], "bytes": len(body)}) + "\n")
        sys.stdout.flush()
        sys.stdout.buffer.write(body)
        sys.stdout.buffer.flush()
"#;

/// A stand-in for the folder build: notes each run, prints the fixture
/// after 0.3 s. Once `slow_prefetch` is called, a run at nice 10 (a
/// Prefetch) notes its pid and never finishes.
const FAKE_YTDLP: &str = r#"#!/bin/sh
echo run >> "$KINE_FAKE_RUNS"
if [ -e "$KINE_FAKE_RUNS.slow-prefetch" ] && [ "$(ps -o nice= -p $$ | tr -d ' ')" != "0" ]; then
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
        self.ytdlp_with(HelperCommand {
            program: self.path("helper"),
            args: vec![
                self.path("received").into(),
                mode.into(),
                FIXTURE.into(),
            ],
        })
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
    let y = fake.ytdlp_with(HelperCommand { program: fake.path("no-venv/bin/python"), args: vec![] });
    let first = y.look_up("6vFeAxg0ixY", Priority::Normal).await;
    assert_eq!(first.via, Via::Folder);
    assert_eq!(first.result.unwrap().watch[0].url, "https://stream.test/96-1");
    assert!(first.fallback.unwrap().contains("no-venv"));
    let second = y.look_up("6vFeAxg0ixY", Priority::Low).await;
    assert_eq!(second.via, Via::Folder);
    assert!(second.fallback.is_none(), "the reason is told once");
    assert_eq!(fake.folder_runs(), 2);
}

#[tokio::test]
async fn a_helper_that_exits_mid_lookup_falls_back_for_the_rest_of_the_run() {
    let fake = Fake::new();
    let y = fake.ytdlp("exit");
    let first = y.look_up("6vFeAxg0ixY", Priority::Normal).await;
    assert_eq!(first.via, Via::Folder);
    assert!(first.result.is_ok());
    assert!(first.fallback.unwrap().contains("helper broke"), "the reason is the helper's last words");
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
    let y = fake.ytdlp_with(HelperCommand { program: fake.path("no-venv/bin/python"), args: vec![] });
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
