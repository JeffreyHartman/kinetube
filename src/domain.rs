//! Domain types. Terms match GLOSSARY.md.

/// One YouTube upload, as listed in a Feed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub channel: Option<String>,
    pub channel_url: Option<String>,
    /// Seconds. None for live streams and some feed entries.
    pub duration: Option<u64>,
    pub views: Option<u64>,
    pub live: bool,
}

impl Video {
    pub fn page_url(&self) -> String {
        format!("https://www.youtube.com/watch?v={}", self.id)
    }

    /// 320x180 JPEG. Built from the ID so every Video has one, even when the
    /// feed entry carries no thumbnail list.
    pub fn thumbnail_url(&self) -> String {
        format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", self.id)
    }
}

/// One Video in the Queue, the Mode it plays in, and where it resumes.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueEntry {
    pub video: Video,
    pub mode: Mode,
    /// Seconds into the Video where it stopped before its end. The next
    /// start of the Queue on this entry starts there.
    pub resume: Option<f64>,
}

/// The Queue with its Current entry, as kinetube keeps it between runs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedQueue {
    pub entries: Vec<QueueEntry>,
    /// The Current entry, as a row counted from 0. One past the last row
    /// when the Queue ran out and stopped.
    pub current: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Feed {
    Home,
    Subscriptions,
    WatchLater,
    Search(String),
    Channel { name: String, url: String, query: Option<String> },
}

impl Feed {
    pub fn label(&self) -> String {
        match self {
            Feed::Home => "Home".into(),
            Feed::Subscriptions => "Subscriptions".into(),
            Feed::WatchLater => "Watch Later".into(),
            Feed::Search(q) => format!("Search: {q}"),
            Feed::Channel { name, query: None, .. } => name.clone(),
            Feed::Channel { name, query: Some(q), .. } => format!("{name}: {q}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Watch,
    Listen,
}

/// What a Player is told to play: a Video's Stream, the title to show, the
/// Mode, and where to start (seconds; `None` is the beginning).
#[derive(Debug, Clone, PartialEq)]
pub struct Play {
    pub stream: String,
    pub title: String,
    pub mode: Mode,
    pub start: Option<f64>,
}

/// What a Feed entry lacks: fetched per Video.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Details {
    pub description: String,
    /// YYYYMMDD as yt-dlp reports it.
    pub upload_date: Option<String>,
    pub views: Option<u64>,
    pub likes: Option<u64>,
    pub channel: Option<String>,
    pub channel_url: Option<String>,
}

/// The tallest picture kinetube asks for in Watch. One Quality covers every
/// Player. A Video that tops out lower plays its tallest picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    #[default]
    P1080,
    P720,
    P480,
    P360,
}

impl Quality {
    pub const ALL: [Quality; 4] = [Quality::P1080, Quality::P720, Quality::P480, Quality::P360];

    pub fn height(self) -> u32 {
        match self {
            Quality::P1080 => 1080,
            Quality::P720 => 720,
            Quality::P480 => 480,
            Quality::P360 => 360,
        }
    }

    /// "1080p".
    pub fn name(self) -> String {
        format!("{}p", self.height())
    }
}

/// One Watch Stream: H.264 video and audio together, at one height.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchStream {
    pub height: u32,
    pub url: String,
}

/// Details plus the Streams for both Modes, from one yt-dlp call.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Resolved {
    pub details: Details,
    /// One Watch Stream per available height, tallest first.
    pub watch: Vec<WatchStream>,
    pub listen: Option<String>,
}

impl Resolved {
    /// The Stream to play in `mode` at `quality`. Every Stream choice goes
    /// through here. Watch takes the tallest height at or below the Quality,
    /// or the shortest height when none is that short. Listen ignores Quality.
    pub fn stream(&self, mode: Mode, quality: Quality) -> Option<&str> {
        match mode {
            Mode::Watch => self
                .watch
                .iter()
                .filter(|w| w.height <= quality.height())
                .max_by_key(|w| w.height)
                .or_else(|| self.watch.iter().min_by_key(|w| w.height))
                .map(|w| w.url.as_str()),
            Mode::Listen => self.listen.as_deref(),
        }
    }

    /// The tallest Watch height this Video has.
    pub fn tallest(&self) -> Option<u32> {
        self.watch.iter().map(|w| w.height).max()
    }
}

/// The TV that TV Players play on: a Roku with the kinetube app, as saved
/// between runs. Its address can change when the router hands out a new
/// one; the serial number says it is still the same TV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tv {
    /// ECP host and port, such as `192.168.1.172:8060`.
    pub address: String,
    pub serial: String,
}

/// A Roku that answered a scan of the home network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundTv {
    pub tv: Tv,
    /// The name set on the Roku, such as "Living Room".
    pub name: String,
    /// Whether the kinetube app is installed, and if not, why.
    pub app: KinetubeApp,
}

impl FoundTv {
    /// The kinetube app is installed, so the Roku can be a TV Player.
    pub fn has_app(&self) -> bool {
        self.app == KinetubeApp::Installed
    }
}

/// Whether a Roku has the kinetube app, and if not, why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KinetubeApp {
    Installed,
    /// Developer mode is on, or the Roku does not say, but the app is not
    /// there. A Roku OS update can remove it.
    NotInstalled,
    DeveloperModeOff,
    /// ECP is set to Limited, so the Roku does not list its apps.
    EcpLimited,
}

impl KinetubeApp {
    /// How messages and the TV list name this state.
    pub fn label(self) -> &'static str {
        match self {
            KinetubeApp::Installed => "kinetube app installed",
            KinetubeApp::NotInstalled => "kinetube app not installed",
            KinetubeApp::DeveloperModeOff => "developer mode off",
            KinetubeApp::EcpLimited => "ECP set to Limited",
        }
    }
}
