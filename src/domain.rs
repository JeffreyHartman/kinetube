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

/// Details plus the Streams for both Modes, from one yt-dlp call.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Resolved {
    pub details: Details,
    pub watch: Option<String>,
    pub listen: Option<String>,
}

impl Resolved {
    pub fn stream(&self, mode: Mode) -> Option<&str> {
        match mode {
            Mode::Watch => self.watch.as_deref(),
            Mode::Listen => self.listen.as_deref(),
        }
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
