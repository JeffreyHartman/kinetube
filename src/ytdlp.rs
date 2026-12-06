//! Adapter around the yt-dlp command. Everything kinetube knows about YouTube
//! comes through here: Feeds, Details and Streams.

use crate::domain::{Feed, Video};
use anyhow::{Context, Result};
use serde::Deserialize;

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
#[derive(Debug, Clone)]
pub struct YtDlp {
    pub bin: std::path::PathBuf,
    /// Browser whose YouTube login cookies yt-dlp reads.
    pub browser: String,
}

impl YtDlp {
    /// `KINE_YTDLP` and `KINE_BROWSER` override the defaults: yt-dlp from
    /// PATH (or ~/.local/bin), Safari on macOS / Firefox elsewhere.
    pub fn from_env() -> Self {
        let home = std::env::var("HOME").unwrap_or_default();
        let bin = std::env::var("KINE_YTDLP").map(Into::into).unwrap_or_else(|_| {
            let local = std::path::PathBuf::from(format!("{home}/.local/bin/yt-dlp"));
            if local.exists() { local } else { "yt-dlp".into() }
        });
        let default_browser = if cfg!(target_os = "macos") { "safari" } else { "firefox" };
        YtDlp {
            bin,
            browser: std::env::var("KINE_BROWSER").unwrap_or_else(|_| default_browser.into()),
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
        self.resolve_at(video_id, Priority::Normal).await
    }

    /// `resolve` at low CPU priority: the UI and any playing Player get the
    /// CPU first. One lookup is ~7 s of CPU, close to a whole core on the
    /// target Macs.
    pub async fn prefetch(&self, video_id: &str) -> Result<crate::domain::Resolved> {
        self.resolve_at(video_id, Priority::Low).await
    }

    async fn resolve_at(&self, video_id: &str, priority: Priority) -> Result<crate::domain::Resolved> {
        let json = match self.run(&resolve_args(video_id), priority).await {
            Err(e) if is_embed_disabled(&e.to_string()) => {
                self.run(&default_client_args(video_id), priority).await?
            }
            other => other?,
        };
        parse_resolved(&json)
    }
}

/// The API clients a Stream lookup asks, as a yt-dlp `--extractor-args`
/// value. `web_embedded` gives the H.264 HLS Watch Streams and `tv_samsung`
/// gives format 18 and the Listen audio, so one lookup covers both Modes.
/// yt-dlp's default clients cost 0.2–0.3 s more and add nothing kinetube uses.
pub const LOOKUP_CLIENTS: &str = "youtube:player_client=web_embedded,tv_samsung";

/// yt-dlp arguments for one Video's lookup, asking only `LOOKUP_CLIENTS`.
/// `--no-check-formats`: kinetube chooses the Streams itself
/// (`parse_resolved`), and yt-dlp's format test waits 2 s and downloads part
/// of a Stream on every lookup.
pub fn resolve_args(video_id: &str) -> Vec<String> {
    let mut args = default_client_args(video_id);
    args.splice(0..0, ["--extractor-args".to_string(), LOOKUP_CLIENTS.to_string()]);
    args
}

/// `resolve_args` without the client argument: yt-dlp asks its default
/// clients. The retry when `is_embed_disabled`.
pub fn default_client_args(video_id: &str) -> Vec<String> {
    vec![
        "-J".into(),
        "--no-playlist".into(),
        "--no-check-formats".into(),
        format!("https://www.youtube.com/watch?v={video_id}"),
    ]
}

/// Whether a lookup's error says YouTube refused `web_embedded` because the
/// Video has embedding turned off. yt-dlp reports it as
/// "Video unavailable. Playback on other websites has been disabled by the
/// video owner" (seen on MeJVWBSsPAY). Such a lookup runs once more with
/// `default_client_args`.
pub fn is_embed_disabled(error: &str) -> bool {
    error.contains("Playback on other websites has been disabled")
}

#[derive(Clone, Copy)]
enum Priority {
    Normal,
    Low,
}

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
