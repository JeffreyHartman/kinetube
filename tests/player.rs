use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use kinetube::domain::{Mode, Play};
use kinetube::player::Ipc;

fn play(stream: &str, title: &str, mode: Mode, start: Option<f64>) -> Play {
    Play { stream: stream.into(), title: title.into(), mode, start }
}

/// A stand-in for mpv's JSON IPC server. Records each command it receives and
/// answers get_property from `props` (missing → "property unavailable").
struct FakeMpv {
    path: PathBuf,
    received: Arc<Mutex<Vec<Value>>>,
    _dir: tempfile::TempDir,
}

fn fake_mpv(props: HashMap<&'static str, Value>) -> FakeMpv {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mpv.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let received = Arc::new(Mutex::new(Vec::new()));
    let rec = received.clone();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let rec = rec.clone();
            let props = props.clone();
            tokio::spawn(async move {
                let (r, mut w) = stream.into_split();
                // mpv pushes unsolicited events; the client must skip them.
                w.write_all(b"{\"event\":\"idle\"}\n").await.unwrap();
                let mut lines = BufReader::new(r).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let msg: Value = serde_json::from_str(&line).unwrap();
                    rec.lock().unwrap().push(msg["command"].clone());
                    let id = msg["request_id"].clone();
                    let cmd = &msg["command"];
                    let reply = if cmd[0] == "get_property" {
                        match props.get(cmd[1].as_str().unwrap()) {
                            Some(v) => json!({"data": v, "request_id": id, "error": "success"}),
                            None => json!({"request_id": id, "error": "property unavailable"}),
                        }
                    } else {
                        json!({"data": null, "request_id": id, "error": "success"})
                    };
                    w.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
                }
            });
        }
    });
    FakeMpv { path, received, _dir: dir }
}

/// After a Listen, IINA keeps video off for later files, so Watch turns it on.
#[tokio::test]
async fn load_replaces_the_current_video_and_unpauses() {
    let mpv = fake_mpv(HashMap::new());
    let ipc = Ipc::new(&mpv.path);
    ipc.load(&play("https://stream.test/96-1", "Song A", Mode::Watch, None)).await.unwrap();
    ipc.load(&play("https://stream.test/140", "Song B", Mode::Listen, None)).await.unwrap();
    let got = mpv.received.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![
            json!(["loadfile", "https://stream.test/96-1", "replace", -1,
                   {"force-media-title": "Song A", "vid": "auto"}]),
            json!(["set_property", "pause", false]),
            json!(["loadfile", "https://stream.test/140", "replace", -1,
                   {"force-media-title": "Song B", "vid": "no"}]),
            json!(["set_property", "pause", false]),
        ]
    );
}

/// A half-watched Queue Video resumes; mpv takes the start as a file option.
#[tokio::test]
async fn load_with_a_start_position_starts_the_video_there() {
    let mpv = fake_mpv(HashMap::new());
    let ipc = Ipc::new(&mpv.path);
    ipc.load(&play("https://stream.test/96-1", "Song A", Mode::Watch, Some(61.5))).await.unwrap();
    let got = mpv.received.lock().unwrap().clone();
    assert_eq!(
        got[0],
        json!(["loadfile", "https://stream.test/96-1", "replace", -1,
               {"force-media-title": "Song A", "vid": "auto", "start": "61.5"}])
    );
}

#[tokio::test]
async fn status_reads_now_playing() {
    let mpv = fake_mpv(HashMap::from([
        ("media-title", json!("Song A")),
        ("time-pos", json!(61.5)),
        ("duration", json!(231.99)),
        ("pause", json!(false)),
        ("path", json!("https://stream.test/96-1")),
        ("eof-reached", json!(false)),
    ]));
    let s = Ipc::new(&mpv.path).status().await.unwrap();
    assert_eq!(s.title.as_deref(), Some("Song A"));
    assert_eq!(s.position, Some(61.5));
    assert_eq!(s.duration, Some(231.99));
    assert!(!s.paused);
    assert_eq!(s.stream.as_deref(), Some("https://stream.test/96-1"));
    assert!(!s.ended);
}

/// With keep-open, a Player stays on the last frame when its Video ends and
/// sets eof-reached. That is how kinetube learns the Video ended.
#[tokio::test]
async fn status_reports_the_end_of_the_video() {
    let mpv = fake_mpv(HashMap::from([
        ("path", json!("https://stream.test/96-1")),
        ("pause", json!(true)),
        ("eof-reached", json!(true)),
    ]));
    let s = Ipc::new(&mpv.path).status().await.unwrap();
    assert!(s.ended);
    assert_eq!(s.stream.as_deref(), Some("https://stream.test/96-1"));
}

#[tokio::test]
async fn status_while_loading_has_no_position() {
    let mpv = fake_mpv(HashMap::from([("pause", json!(true))]));
    let s = Ipc::new(&mpv.path).status().await.unwrap();
    assert_eq!(s.title, None);
    assert_eq!(s.position, None);
    assert!(s.paused);
    assert_eq!(s.stream, None);
    assert!(!s.ended);
}

#[tokio::test]
async fn transport_commands() {
    let mpv = fake_mpv(HashMap::new());
    let ipc = Ipc::new(&mpv.path);
    ipc.toggle_pause().await.unwrap();
    ipc.seek(-10.0).await.unwrap();
    let got = mpv.received.lock().unwrap().clone();
    assert_eq!(got, vec![json!(["cycle", "pause"]), json!(["seek", -10.0, "relative"])]);
}

/// Stopping acts like the Video ended: paused on its last frame, window open.
/// The seek is exact, so an HLS Stream reaches its end (ADR 0001).
#[tokio::test]
async fn stop_pauses_at_the_end_of_the_video() {
    let mpv = fake_mpv(HashMap::new());
    Ipc::new(&mpv.path).stop().await.unwrap();
    let got = mpv.received.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![json!(["set_property", "pause", true]), json!(["seek", 100, "absolute-percent+exact"])]
    );
}

#[tokio::test]
async fn a_closed_player_is_an_error_not_a_hang() {
    let dir = tempfile::tempdir().unwrap();
    let ipc = Ipc::new(&dir.path().join("gone.sock"));
    assert!(ipc.status().await.is_err());
}

#[tokio::test]
async fn a_player_is_ready_once_its_first_video_is_loaded() {
    // IINA opens the socket before loading its first file, and that load
    // replaces whatever was loaded before it.
    let mpv = fake_mpv(HashMap::from([("path", json!("https://stream.test/96-1"))]));
    kinetube::player::wait_ready(&Ipc::new(&mpv.path), std::time::Duration::from_secs(2))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_player_with_nothing_loaded_is_not_ready() {
    let mpv = fake_mpv(HashMap::new());
    let r = kinetube::player::wait_ready(&Ipc::new(&mpv.path), std::time::Duration::from_millis(500)).await;
    assert!(r.is_err());
}

/// kinetube holds the Queue, so a Player is never sent playlist commands.
#[tokio::test]
async fn no_playlist_commands_are_ever_sent() {
    let mpv = fake_mpv(HashMap::from([("eof-reached", json!(true))]));
    let ipc = Ipc::new(&mpv.path);
    ipc.load(&play("https://stream.test/96-1", "Song A", Mode::Watch, None)).await.unwrap();
    ipc.toggle_pause().await.unwrap();
    ipc.seek(10.0).await.unwrap();
    ipc.stop().await.unwrap();
    ipc.status().await.unwrap();
    let got = mpv.received.lock().unwrap().clone();
    for cmd in &got {
        let name = cmd[0].as_str().unwrap();
        assert!(!name.starts_with("playlist"), "{cmd}");
        assert!(!cmd.to_string().contains("append"), "{cmd}");
    }
}
