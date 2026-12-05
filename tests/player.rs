use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use kinetube::domain::Mode;
use kinetube::player::{Ipc, Placement};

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
async fn playing_now_replaces_the_current_video_and_unpauses() {
    let mpv = fake_mpv(HashMap::new());
    let ipc = Ipc::new(&mpv.path);
    ipc.load("https://stream.test/96-1", "Song A", Mode::Watch, Placement::Now)
        .await
        .unwrap();
    let got = mpv.received.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![
            json!(["loadfile", "https://stream.test/96-1", "replace", -1,
                   {"force-media-title": "Song A", "vid": "auto"}]),
            json!(["set_property", "pause", false]),
        ]
    );
}

#[tokio::test]
async fn queueing_appends_and_starts_if_the_player_is_idle() {
    let mpv = fake_mpv(HashMap::new());
    let ipc = Ipc::new(&mpv.path);
    ipc.load("https://stream.test/140", "Song B", Mode::Listen, Placement::Queue)
        .await
        .unwrap();
    let got = mpv.received.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![
            json!(["loadfile", "https://stream.test/140", "append-play", -1,
                   {"force-media-title": "Song B", "vid": "no"}]),
            json!(["get_property", "eof-reached"]),
        ]
    );
}

#[tokio::test]
async fn status_reads_now_playing() {
    let mpv = fake_mpv(HashMap::from([
        ("media-title", json!("Song A")),
        ("time-pos", json!(61.5)),
        ("duration", json!(231.99)),
        ("pause", json!(false)),
        ("playlist-pos", json!(0)),
        ("playlist-count", json!(3)),
        ("playlist", json!([
            {"filename": "u1", "title": "Song A", "current": true, "playing": true},
            {"filename": "u2", "title": "Song B"},
            {"filename": "u3"}
        ])),
    ]));
    let s = Ipc::new(&mpv.path).status().await.unwrap();
    assert_eq!(s.title.as_deref(), Some("Song A"));
    assert_eq!(s.position, Some(61.5));
    assert_eq!(s.duration, Some(231.99));
    assert!(!s.paused);
    assert_eq!(s.queue_pos, Some(0));
    assert_eq!(s.queue, vec!["Song A".to_string(), "Song B".into(), "u3".into()]);
}

#[tokio::test]
async fn status_while_loading_has_no_position() {
    let mpv = fake_mpv(HashMap::from([("pause", json!(true))]));
    let s = Ipc::new(&mpv.path).status().await.unwrap();
    assert_eq!(s.title, None);
    assert_eq!(s.position, None);
    assert!(s.paused);
    assert!(s.queue.is_empty());
}

#[tokio::test]
async fn transport_commands() {
    let mpv = fake_mpv(HashMap::new());
    let ipc = Ipc::new(&mpv.path);
    ipc.toggle_pause().await.unwrap();
    ipc.next().await.unwrap();
    ipc.seek(-10.0).await.unwrap();
    let got = mpv.received.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![
            json!(["cycle", "pause"]),
            json!(["playlist-next", "force"]),
            json!(["seek", -10.0, "relative"]),
        ]
    );
}

#[tokio::test]
async fn a_closed_player_is_an_error_not_a_hang() {
    let dir = tempfile::tempdir().unwrap();
    let ipc = Ipc::new(&dir.path().join("gone.sock"));
    assert!(ipc.status().await.is_err());
}

#[tokio::test]
async fn queue_rows_can_be_jumped_to_and_removed() {
    let mpv = fake_mpv(HashMap::new());
    let ipc = Ipc::new(&mpv.path);
    ipc.play_index(2).await.unwrap();
    ipc.remove_index(1).await.unwrap();
    let got = mpv.received.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![
            json!(["playlist-play-index", 2]),
            json!(["set_property", "pause", false]),
            json!(["playlist-remove", 1]),
        ]
    );
}

#[tokio::test]
async fn a_player_is_ready_once_its_first_video_is_in_the_queue() {
    // IINA opens the socket before loading its first file, and that load
    // replaces the playlist: anything queued earlier is lost.
    let mpv = fake_mpv(HashMap::from([("playlist", json!([{"filename": "u1"}]))]));
    kinetube::player::wait_ready(&Ipc::new(&mpv.path), std::time::Duration::from_secs(2))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_player_with_an_empty_queue_is_not_ready() {
    let mpv = fake_mpv(HashMap::from([("playlist", json!([]))]));
    let r = kinetube::player::wait_ready(&Ipc::new(&mpv.path), std::time::Duration::from_millis(500)).await;
    assert!(r.is_err());
}

/// With keep-open, a Player whose Queue ended pauses on the last frame and is
/// not idle, so append-play alone would leave the queued Video waiting.
#[tokio::test]
async fn queueing_after_the_queue_ended_plays_the_new_video() {
    let mpv = fake_mpv(HashMap::from([("eof-reached", json!(true))]));
    let ipc = Ipc::new(&mpv.path);
    ipc.load("https://stream.test/140", "Song B", Mode::Listen, Placement::Queue)
        .await
        .unwrap();
    let got = mpv.received.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![
            json!(["loadfile", "https://stream.test/140", "append-play", -1,
                   {"force-media-title": "Song B", "vid": "no"}]),
            json!(["get_property", "eof-reached"]),
            json!(["playlist-next", "force"]),
            json!(["set_property", "pause", false]),
        ]
    );
}
