//! The TV Player over ECP, checked against a fake Roku HTTP server on a
//! local port. Each test checks the exact requests the TV gets.

use kinetube::domain::{KinetubeApp, Mode, Play, Tv};
use kinetube::player::Status;
use kinetube::tv::{kinetube_app, TvPlayer};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const SERIAL: &str = "X00000TEST01";

/// The kinetube app is running on the TV.
const DEV_ACTIVE: &str = r#"<?xml version="1.0" encoding="UTF-8" ?>
<active-app>
	<app id="dev" type="appl" version="0.1.1">kinetube</app>
</active-app>
"#;

/// The Roku home screen: the kinetube app exited (Home or Back).
const HOME_ACTIVE: &str = r#"<?xml version="1.0" encoding="UTF-8" ?>
<active-app>
	<app>Roku</app>
</active-app>
"#;

/// Replies that change when a command arrives: POST path → (GET path, new reply).
type Reactions = Arc<Mutex<HashMap<String, (String, String)>>>;

/// A stand-in for a Roku's ECP server. Records each request as
/// "METHOD /path?query" and answers GETs from `replies` by path.
struct FakeRoku {
    address: String,
    requests: Arc<Mutex<Vec<String>>>,
    replies: Arc<Mutex<HashMap<String, String>>>,
    reactions: Reactions,
}

impl FakeRoku {
    fn start() -> FakeRoku {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let replies: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(HashMap::new()));
        let reactions: Reactions = Arc::new(Mutex::new(HashMap::new()));
        let (rec, rep, react) = (requests.clone(), replies.clone(), reactions.clone());
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut conn) = conn else { return };
                let mut reader = BufReader::new(conn.try_clone().unwrap());
                let mut first = String::new();
                if reader.read_line(&mut first).is_err() {
                    continue;
                }
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                        break;
                    }
                }
                let mut parts = first.split_whitespace();
                let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
                rec.lock().unwrap().push(format!("{method} {target}"));
                let path = target.split('?').next().unwrap();
                if method == "POST" {
                    if let Some((get, body)) = react.lock().unwrap().get(path).cloned() {
                        rep.lock().unwrap().insert(get, body);
                    }
                }
                let body = rep.lock().unwrap().get(path).cloned().unwrap_or_default();
                let _ = write!(
                    conn,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let roku = FakeRoku { address, requests, replies, reactions };
        roku.reply("/query/device-info", &device_info(SERIAL));
        roku.reply("/query/active-app", DEV_ACTIVE);
        roku
    }

    fn reply(&self, path: &str, body: &str) {
        self.replies.lock().unwrap().insert(path.into(), body.into());
    }

    /// Once a POST to `command` arrives, GETs of `path` get `body`.
    fn on_command(&self, command: &str, path: &str, body: &str) {
        self.reactions.lock().unwrap().insert(command.into(), (path.into(), body.into()));
    }

    fn tv(&self) -> Tv {
        Tv { address: self.address.clone(), serial: SERIAL.into() }
    }

    /// The POSTs so far, the commands the TV got. GETs are queries.
    fn commands(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().filter(|r| r.starts_with("POST ")).cloned().collect()
    }
}

fn device_info(serial: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n<device-info>\n\t<serial-number>{serial}</serial-number>\n\t<user-device-name>Living Room</user-device-name>\n\t<power-mode>DisplayOff</power-mode>\n</device-info>\n"
    )
}

const STREAM: &str = "https://stream.test/95?a=1&b=x y";
const STREAM_ENCODED: &str = "https%3A%2F%2Fstream.test%2F95%3Fa%3D1%26b%3Dx%20y";

/// Play `STREAM` (title "Lofi"), `start` seconds in if given.
fn play(start: Option<f64>) -> Play {
    Play { stream: STREAM.into(), title: "Lofi".into(), mode: Mode::Watch, start }
}

#[test]
fn start_turns_the_tv_on_then_launches_the_app_at_the_position() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    tv.start(&play(Some(83.5))).unwrap();
    assert_eq!(
        roku.commands(),
        vec![
            "POST /keypress/PowerOn".to_string(),
            format!("POST /launch/dev?url={STREAM_ENCODED}&start=83.5"),
        ]
    );
}

/// A `query/media-player` reply captured from the real TV (TCL 50S425,
/// Roku OS 16.0.4) while the kinetube app played YouTube's combined 720p HLS
/// Stream. A one-quality playlist shows `bitrate="128000"` and `width="0"`,
/// though the picture is fine.
const PLAYING_HLS: &str = include_str!("fixtures/roku_media_player_hls.xml");

fn paused(xml: &str) -> String {
    xml.replace("state=\"play\"", "state=\"pause\"")
}

#[test]
fn with_the_app_open_a_load_goes_to_the_app_as_input() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    tv.load(&play(None)).unwrap();
    tv.load(&play(Some(12.0))).unwrap();
    assert_eq!(
        roku.commands(),
        vec![
            format!("POST /input?cmd=load&url={STREAM_ENCODED}"),
            format!("POST /input?cmd=load&url={STREAM_ENCODED}&start=12"),
        ]
    );
}

#[test]
fn pause_resume_seek_and_stop_go_to_the_app_as_input() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    roku.reply("/query/media-player", PLAYING_HLS);
    tv.toggle_pause().unwrap();
    roku.reply("/query/media-player", &paused(PLAYING_HLS));
    tv.toggle_pause().unwrap();
    tv.seek(-10.0).unwrap();
    tv.seek(10.0).unwrap();
    tv.stop().unwrap();
    assert_eq!(
        roku.commands(),
        vec![
            "POST /input?cmd=pause",
            "POST /input?cmd=resume",
            "POST /input?cmd=seek&by=-10",
            "POST /input?cmd=seek&by=10",
            "POST /input?cmd=stop",
        ]
    );
}

#[test]
fn now_playing_comes_from_the_media_player_query() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    tv.load(&play(None)).unwrap();
    roku.reply("/query/media-player", PLAYING_HLS);
    assert_eq!(
        tv.status().unwrap(),
        Status {
            title: Some("Lofi".into()),
            position: Some(93.094),
            duration: Some(3673.768),
            paused: false,
            stream: Some(STREAM.into()),
            ended: false,
            stopped: false,
        }
    );
    roku.reply("/query/media-player", &paused(PLAYING_HLS));
    assert!(tv.status().unwrap().paused, "the remote's pause shows in Now Playing");
}

#[test]
fn an_exited_app_reads_as_stopped() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    tv.load(&play(None)).unwrap();
    roku.reply("/query/media-player", PLAYING_HLS);
    roku.reply("/query/active-app", HOME_ACTIVE);
    let s = tv.status().unwrap();
    assert!(s.stopped);
    assert!(!s.ended, "leaving the app is not the end of the Video");
    assert_eq!(s.stream.as_deref(), Some(STREAM), "the Stream it stopped on");
    assert_eq!(s.position, None);
}

#[test]
fn a_load_after_the_app_exited_starts_it_again() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    roku.reply("/query/active-app", HOME_ACTIVE);
    // The fake TV opens the app once it is launched.
    roku.on_command("/launch/dev", "/query/active-app", DEV_ACTIVE);
    tv.load(&play(Some(5.0))).unwrap();
    assert_eq!(
        roku.commands(),
        vec!["POST /keypress/PowerOn".to_string(), format!("POST /launch/dev?url={STREAM_ENCODED}&start=5")]
    );
}

#[test]
fn the_end_of_a_video_is_read_from_the_tv() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    tv.load(&play(None)).unwrap();
    roku.reply("/query/media-player", PLAYING_HLS);
    assert!(!tv.status().unwrap().ended);
    roku.reply("/query/media-player", &PLAYING_HLS.replace("<position>93094 ms", "<position>3673368 ms"));
    assert!(!tv.status().unwrap().ended, "the last second still plays");
    roku.reply("/query/media-player", &PLAYING_HLS.replace("<position>93094 ms", "<position>3673768 ms"));
    assert!(tv.status().unwrap().ended, "the position reached the length");
    roku.reply("/query/media-player", "<player error=\"false\" state=\"close\"/>");
    assert!(tv.status().unwrap().ended, "an ended Video stays ended until the next load");
    tv.load(&play(None)).unwrap();
    roku.reply("/query/media-player", PLAYING_HLS);
    assert!(!tv.status().unwrap().ended, "a new load starts over");
    roku.reply("/query/media-player", &PLAYING_HLS.replace("state=\"play\"", "state=\"finished\""));
    assert!(tv.status().unwrap().ended, "the TV says it finished");
}

#[test]
fn a_paused_or_live_video_at_its_length_has_not_ended() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    tv.load(&play(None)).unwrap();
    let at_length = PLAYING_HLS.replace("<position>93094 ms", "<position>3673768 ms");
    roku.reply("/query/media-player", &paused(&at_length));
    assert!(!tv.status().unwrap().ended, "paused on the last frame by the remote");
    roku.reply("/query/media-player", &at_length.replace(">false</is_live>", ">true</is_live>"));
    assert!(!tv.status().unwrap().ended, "a live stream's length keeps growing");
    roku.reply("/query/media-player", &at_length);
    assert!(tv.status().unwrap().ended);
}

#[test]
fn a_saved_tv_that_does_not_answer_or_is_another_device_fails_to_connect() {
    let roku = FakeRoku::start();
    let other = Tv { address: roku.address.clone(), serial: "SOMEONE-ELSE".into() };
    assert!(TvPlayer::connect(&other).is_err());
    let gone = Tv { address: "127.0.0.1:9".into(), serial: SERIAL.into() };
    assert!(TvPlayer::connect(&gone).is_err());
}

/// A `query/device-info` reply with `developer-enabled` and
/// `ecp-setting-mode` set as on the real TV.
fn roku_info(developer: &str, ecp: &str) -> String {
    format!("<device-info>\n\t<serial-number>{SERIAL}</serial-number>\n\t<ecp-setting-mode>{ecp}</ecp-setting-mode>\n\t<developer-enabled>{developer}</developer-enabled>\n</device-info>\n")
}

#[test]
fn device_info_and_the_apps_query_tell_why_a_roku_has_no_kinetube_app() {
    let with_app = "<apps>\n\t<app id=\"12\" type=\"appl\" version=\"5.1.0\">Netflix</app>\n\t<app id=\"dev\" type=\"appl\" version=\"0.2.1\">kinetube</app>\n</apps>\n";
    let other_dev_app = "<apps>\n\t<app id=\"dev\" type=\"appl\" version=\"1.0.0\">Some other test app</app>\n</apps>\n";
    let no_dev_app = "<apps>\n\t<app id=\"12\" type=\"appl\" version=\"5.1.0\">Netflix</app>\n</apps>\n";
    let on = roku_info("true", "enabled");
    assert_eq!(kinetube_app(&on, Some(with_app)), KinetubeApp::Installed);
    assert_eq!(kinetube_app(&on, Some(other_dev_app)), KinetubeApp::NotInstalled);
    assert_eq!(kinetube_app(&on, Some(no_dev_app)), KinetubeApp::NotInstalled, "developer mode on, app removed");
    assert_eq!(kinetube_app(&roku_info("false", "enabled"), Some(no_dev_app)), KinetubeApp::DeveloperModeOff);
    assert_eq!(
        kinetube_app(&roku_info("true", "limited"), Some("ECP command not allowed in Limited mode.")),
        KinetubeApp::EcpLimited
    );
    assert_eq!(kinetube_app(&on, None), KinetubeApp::NotInstalled, "the apps query failed");
    assert_eq!(kinetube_app(&device_info(SERIAL), Some(no_dev_app)), KinetubeApp::NotInstalled, "an older Roku that does not report developer mode");
}

#[test]
fn each_reason_has_one_label() {
    assert_eq!(KinetubeApp::Installed.label(), "kinetube app installed");
    assert_eq!(KinetubeApp::NotInstalled.label(), "kinetube app not installed");
    assert_eq!(KinetubeApp::DeveloperModeOff.label(), "developer mode off");
    assert_eq!(KinetubeApp::EcpLimited.label(), "ECP set to Limited");
}

/// A `query/media-player` reply captured from the real TV at the end of a
/// YouTube HLS Stream: the TV never says `finished`. It stays in `buffer`
/// (a spinner on screen) a tenth of a second short of the length.
const STALLED_END: &str = include_str!("fixtures/roku_media_player_stalled_end.xml");

#[test]
fn a_video_that_stalls_at_its_end_has_ended() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    tv.load(&play(None)).unwrap();
    roku.reply("/query/media-player", &PLAYING_HLS.replace("<duration>3673768", "<duration>160891"));
    assert!(!tv.status().unwrap().ended);
    roku.reply("/query/media-player", STALLED_END);
    assert!(tv.status().unwrap().ended);
}

#[test]
fn a_buffer_far_from_the_end_has_not_ended() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    tv.load(&play(None)).unwrap();
    roku.reply("/query/media-player", PLAYING_HLS);
    tv.status().unwrap();
    roku.reply("/query/media-player", &STALLED_END.replace("<duration>160891", "<duration>3673768"));
    assert!(!tv.status().unwrap().ended);
}

#[test]
fn the_last_videos_stall_right_after_a_load_is_not_the_new_videos_end() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    tv.load(&play(None)).unwrap();
    roku.reply("/query/media-player", STALLED_END);
    assert!(!tv.status().unwrap().ended, "the new Stream has not played yet");
    roku.reply("/query/media-player", &STALLED_END.replace("<duration>160891", "<duration>288136"));
    assert!(!tv.status().unwrap().ended);
}

#[test]
fn a_video_the_app_stopped_close_to_its_end_has_ended() {
    let roku = FakeRoku::start();
    let mut tv = TvPlayer::connect(&roku.tv()).unwrap();
    tv.load(&play(None)).unwrap();
    // What the real TV reports once the app stopped a stall at the end.
    let stopped = "<player error=\"false\" state=\"close\"/>";
    roku.reply("/query/media-player", PLAYING_HLS);
    tv.status().unwrap();
    roku.reply("/query/media-player", stopped);
    assert!(!tv.status().unwrap().ended, "stopped far from the end");
    roku.reply("/query/media-player", &PLAYING_HLS.replace("<position>93094 ms", "<position>3672000 ms"));
    assert!(!tv.status().unwrap().ended, "the last seconds still play");
    roku.reply("/query/media-player", stopped);
    assert!(tv.status().unwrap().ended, "the app stopped its stall at the end");
}
