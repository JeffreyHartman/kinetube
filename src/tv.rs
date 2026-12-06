//! TV Players: the kinetube app on a Roku TV, controlled over ECP on port
//! 8060 (docs/adr/0004). The app is sideloaded in developer mode and shows
//! up in ECP as the app with ID `dev`. Blocking: call from a thread of its
//! own or `spawn_blocking`.

use crate::domain::{FoundTv, KinetubeApp, Play, Tv};
use crate::player::Status;
use anyhow::{Context, Result, bail};
use std::time::Duration;

const IO_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a TV gets to wake up and open the kinetube app.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(20);
/// How often `start` asks whether the app is open yet. ECP sends no event
/// when an app opens, so asking again is the only way to know; at most
/// `LAUNCH_TIMEOUT / LAUNCH_POLL` (about 67) questions per start.
const LAUNCH_POLL: Duration = Duration::from_millis(300);
/// At the end of a YouTube HLS Stream the TV never says `finished`: it
/// stalls in `buffer` about 0.1 s short of the length. A stall this close
/// to the length is the end.
const STALL_AT_END: f64 = 1.0;
/// The kinetube app stops a Video that stalled at its end. The last poll
/// before that stop saw it play at most this far from its length.
const STOPPED_AT_END: f64 = 3.0;

/// One Roku's ECP server.
#[derive(Debug, Clone)]
struct Ecp {
    base: String,
    agent: ureq::Agent,
}

impl Ecp {
    fn new(address: &str) -> Ecp {
        let agent = ureq::Agent::config_builder().timeout_global(Some(IO_TIMEOUT)).build().new_agent();
        Ecp { base: format!("http://{address}"), agent }
    }

    fn get(&self, path: &str) -> Result<String> {
        let url = format!("{}{path}", self.base);
        self.agent
            .get(&url)
            .call()
            .with_context(|| format!("TV request {path}"))?
            .body_mut()
            .read_to_string()
            .with_context(|| format!("TV reply to {path}"))
    }

    /// POST `path` with the query `params`, values percent-encoded.
    fn post<V: AsRef<str>>(&self, path: &str, params: &[(&str, V)]) -> Result<()> {
        let mut url = format!("{}{path}", self.base);
        for (i, (k, v)) in params.iter().enumerate() {
            url.push(if i == 0 { '?' } else { '&' });
            url.push_str(k);
            url.push('=');
            url.push_str(&encode(v.as_ref()));
        }
        self.agent.post(&url).send_empty().with_context(|| format!("TV command {path}"))?;
        Ok(())
    }
}

/// The parameters that tell the kinetube app what to play, for both
/// `launch/dev` and a `load` input: the Stream URL and the start position.
fn play_params(play: &Play) -> Vec<(&'static str, String)> {
    let mut params = vec![("url", play.stream.clone())];
    if let Some(s) = play.start {
        params.push(("start", s.to_string()));
    }
    params
}

/// Percent-encode everything except RFC 3986's unreserved characters.
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The text inside the first `<tag ...>...</tag>`.
fn tag_text<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = xml.find(&format!("<{tag}"))?;
    let body = open + xml[open..].find('>')? + 1;
    let end = body + xml[body..].find(&format!("</{tag}>"))?;
    Some(xml[body..end].trim())
}

/// The value of `name="..."` in the first `<tag ...>`.
fn attr<'a>(xml: &'a str, tag: &str, name: &str) -> Option<&'a str> {
    let open = xml.find(&format!("<{tag} "))?;
    let head = &xml[open..open + xml[open..].find('>')?];
    let key = format!(" {name}=\"");
    let start = head.find(&key)? + key.len();
    let end = start + head[start..].find('"')?;
    Some(&head[start..end])
}

/// "83456 ms" as seconds.
fn seconds(text: &str) -> Option<f64> {
    text.trim_end_matches("ms").trim().parse::<f64>().ok().map(|ms| ms / 1000.0)
}

/// A TV Player: the kinetube app on one TV.
pub struct TvPlayer {
    ecp: Ecp,
    /// The Stream and title kinetube last sent. The TV does not report them.
    stream: Option<String>,
    title: Option<String>,
    /// That Stream played to its end. Stays set until the next load, since
    /// the TV may report a closed player, not an ended one, afterwards.
    ended: bool,
    /// The TV played that Stream. Until then its replies may still be about
    /// the Video before, such as that Video's stall at its end.
    played: bool,
    /// The last poll saw that Stream play or buffer within `STOPPED_AT_END`
    /// of its length.
    near_end: bool,
}

impl TvPlayer {
    /// Check that the saved TV answers at its address and is still the same
    /// TV. Fails when it does not answer, so the caller can scan again.
    pub fn connect(tv: &Tv) -> Result<TvPlayer> {
        let ecp = Ecp::new(&tv.address);
        let info = ecp.get("/query/device-info").context("the TV did not answer")?;
        let serial = tag_text(&info, "serial-number").unwrap_or("");
        if serial != tv.serial {
            bail!("another device answers at {} (serial {serial})", tv.address);
        }
        Ok(TvPlayer { ecp, stream: None, title: None, ended: false, played: false, near_end: false })
    }

    /// Turn the TV on and open the kinetube app playing `stream`, `start`
    /// seconds in if given. Returns once the app is open.
    pub fn start(&mut self, play: &Play) -> Result<()> {
        self.ecp.post::<&str>("/keypress/PowerOn", &[])?;
        self.sent(play);
        self.ecp.post("/launch/dev", &play_params(play))?;
        let deadline = std::time::Instant::now() + LAUNCH_TIMEOUT;
        while !self.app_open()? {
            if std::time::Instant::now() >= deadline {
                bail!("the kinetube app did not open within {}s", LAUNCH_TIMEOUT.as_secs());
            }
            std::thread::sleep(LAUNCH_POLL);
        }
        Ok(())
    }

    /// Play `play` now, replacing the Video the TV is on. Starts the app
    /// again if it has exited. The TV plays Watch whatever `play.mode` says.
    pub fn load(&mut self, play: &Play) -> Result<()> {
        if !self.app_open()? {
            return self.start(play);
        }
        self.sent(play);
        let mut params = vec![("cmd", "load".to_string())];
        params.extend(play_params(play));
        self.ecp.post("/input", &params)
    }

    fn sent(&mut self, play: &Play) {
        self.stream = Some(play.stream.clone());
        self.title = Some(play.title.clone());
        self.ended = false;
        self.played = false;
        self.near_end = false;
    }

    /// Now Playing as the TV reports it; the remote's own buttons show up
    /// here. The Video ended when, after it played, the TV says it finished;
    /// or it plays (not paused, not live) at a position that reached its
    /// length; or it stalls at its end; or it stopped right after a poll saw
    /// it close to its end (the app stops a stall at the end).
    pub fn status(&mut self) -> Result<Status> {
        let known = Status { title: self.title.clone(), stream: self.stream.clone(), ..Default::default() };
        if !self.app_open()? {
            return Ok(Status { stopped: true, ended: self.ended, ..known });
        }
        let xml = self.ecp.get("/query/media-player")?;
        let state = attr(&xml, "player", "state").unwrap_or("");
        let position = tag_text(&xml, "position").and_then(seconds);
        let duration = tag_text(&xml, "duration").and_then(seconds).filter(|d| *d > 0.0);
        // A pause on the last frame (the remote) is no end, and a live
        // stream's length grows as it plays, so neither ends by position.
        let live = tag_text(&xml, "is_live") == Some("true");
        let left = match (position, duration) {
            (Some(p), Some(d)) if !live => Some(d - p),
            _ => None,
        };
        let at_end = match state {
            "finished" => true,
            "play" => left.is_some_and(|l| l <= 0.0),
            "buffer" => left.is_some_and(|l| l <= STALL_AT_END),
            "pause" => false,
            _ => self.near_end,
        };
        self.played |= state == "play";
        if self.stream.is_some() && self.played && at_end {
            self.ended = true;
        }
        self.near_end = matches!(state, "play" | "buffer") && left.is_some_and(|l| l <= STOPPED_AT_END);
        Ok(Status { position, duration, paused: state == "pause", ended: self.ended, ..known })
    }

    /// Pause a playing Video, resume a paused one.
    pub fn toggle_pause(&mut self) -> Result<()> {
        let xml = self.ecp.get("/query/media-player")?;
        let cmd = if attr(&xml, "player", "state") == Some("pause") { "resume" } else { "pause" };
        self.ecp.post("/input", &[("cmd", cmd)])
    }

    /// Seek `by` seconds from the position, back if negative.
    pub fn seek(&mut self, by: f64) -> Result<()> {
        self.ecp.post("/input", &[("cmd", "seek"), ("by", &by.to_string())])
    }

    /// Stop the Video. The app stays open on a black screen.
    pub fn stop(&mut self) -> Result<()> {
        self.ecp.post("/input", &[("cmd", "stop")])
    }

    /// The kinetube app is the app on screen.
    fn app_open(&self) -> Result<bool> {
        let xml = self.ecp.get("/query/active-app")?;
        Ok(xml.contains("id=\"dev\""))
    }
}

/// Scan the home network for Rokus: an SSDP M-SEARCH for `roku:ecp`, then
/// for each answer its name and whether the kinetube app is installed.
/// Answers that come within `wait` count.
pub fn discover(wait: Duration) -> Vec<FoundTv> {
    let mut found: Vec<FoundTv> = vec![];
    for address in ssdp_addresses(wait) {
        let ecp = Ecp::new(&address);
        let Ok(info) = ecp.get("/query/device-info") else { continue };
        let Some(serial) = tag_text(&info, "serial-number").filter(|s| !s.is_empty()) else { continue };
        if found.iter().any(|f| f.tv.serial == serial) {
            continue;
        }
        let name = ["user-device-name", "friendly-device-name", "model-name"]
            .iter()
            .find_map(|t| tag_text(&info, t).filter(|n| !n.is_empty()))
            .unwrap_or("Roku")
            .to_string();
        let apps = ecp.get("/query/apps").ok();
        let app = kinetube_app(&info, apps.as_deref());
        found.push(FoundTv { tv: Tv { address, serial: serial.to_string() }, name, app });
    }
    found
}

/// Whether a Roku has the kinetube app, from its `query/device-info` reply
/// and its `query/apps` reply (`None` if that query failed). A Roku that
/// does not report `developer-enabled` counts as developer mode on.
pub fn kinetube_app(device_info: &str, apps: Option<&str>) -> KinetubeApp {
    let listed = apps.is_some_and(|apps| {
        apps.split("<app ").skip(1).any(|a| a.contains("id=\"dev\"") && a.contains(">kinetube</app>"))
    });
    if listed {
        KinetubeApp::Installed
    } else if tag_text(device_info, "developer-enabled") == Some("false") {
        KinetubeApp::DeveloperModeOff
    } else if tag_text(device_info, "ecp-setting-mode") == Some("limited") {
        KinetubeApp::EcpLimited
    } else {
        KinetubeApp::NotInstalled
    }
}

/// The `host:port` of every Roku that answers an SSDP search.
fn ssdp_addresses(wait: Duration) -> Vec<String> {
    use std::net::UdpSocket;
    let mut out: Vec<String> = vec![];
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else { return out };
    let search = "M-SEARCH * HTTP/1.1\r\nHost: 239.255.255.250:1900\r\nMan: \"ssdp:discover\"\r\nST: roku:ecp\r\nMX: 2\r\n\r\n";
    // UDP can drop a packet; ask twice.
    for _ in 0..2 {
        let _ = sock.send_to(search.as_bytes(), "239.255.255.250:1900");
    }
    let deadline = std::time::Instant::now() + wait;
    let mut buf = [0u8; 2048];
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() || sock.set_read_timeout(Some(left)).is_err() {
            break;
        }
        let Ok((n, _)) = sock.recv_from(&mut buf) else { break };
        let reply = String::from_utf8_lossy(&buf[..n]);
        let location = reply
            .lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case("location"))
            .map(|(_, v)| v.trim().trim_start_matches("http://").trim_end_matches('/').to_string());
        if let Some(addr) = location.filter(|a| !a.is_empty() && !out.contains(a)) {
            out.push(addr);
        }
    }
    out
}
