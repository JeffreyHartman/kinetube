//! The Look: which Theme and Layout kinetube draws with. Names only; the
//! colors and screen splits live in `ui.rs`. Terms match GLOSSARY.md.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    Classic,
    Phosphor,
    Amber,
    Cyberpunk,
}

impl Theme {
    pub const ALL: [Theme; 4] = [Theme::Classic, Theme::Phosphor, Theme::Amber, Theme::Cyberpunk];

    pub fn name(self) -> &'static str {
        match self {
            Theme::Classic => "Classic",
            Theme::Phosphor => "Phosphor",
            Theme::Amber => "Amber",
            Theme::Cyberpunk => "Cyberpunk",
        }
    }

    pub fn next(self) -> Theme {
        next_of(&Theme::ALL, self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// List and preview side by side. No Log.
    #[default]
    Classic,
    /// Classic with the Log along the bottom.
    LogStrip,
    /// List, preview and Log side by side.
    LogColumn,
    /// Thumbnail, Details and Log across the top; the list full width below.
    TopBand,
    /// No preview and no thumbnails: a full-width list, and the newest Log
    /// line in the bar.
    Ticker,
}

impl Layout {
    pub const ALL: [Layout; 5] =
        [Layout::Classic, Layout::LogStrip, Layout::LogColumn, Layout::TopBand, Layout::Ticker];

    pub fn name(self) -> &'static str {
        match self {
            Layout::Classic => "Classic",
            Layout::LogStrip => "Log strip",
            Layout::LogColumn => "Log column",
            Layout::TopBand => "Top band",
            Layout::Ticker => "Ticker",
        }
    }

    pub fn next(self) -> Layout {
        next_of(&Layout::ALL, self)
    }

    /// Whether this Layout draws a thumbnail.
    pub fn shows_preview(self) -> bool {
        self != Layout::Ticker
    }
}

fn next_of<T: Copy + PartialEq>(all: &[T], current: T) -> T {
    let i = all.iter().position(|t| *t == current).unwrap_or(0);
    all[(i + 1) % all.len()]
}

/// Saved between runs as `key = Name` lines. Names are written without
/// spaces, so "Log strip" is saved as `LogStrip`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Look {
    pub theme: Theme,
    pub layout: Layout,
}

impl Look {
    /// Read a saved Look. A missing or unknown value keeps its default, so
    /// a file from an older or newer kinetube never fails to load.
    pub fn parse(text: &str) -> Look {
        let mut look = Look::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            match key.trim() {
                "theme" => {
                    if let Some(t) = Theme::ALL.iter().find(|t| key_name(t.name()) == value) {
                        look.theme = *t;
                    }
                }
                "layout" => {
                    if let Some(l) = Layout::ALL.iter().find(|l| key_name(l.name()) == value) {
                        look.layout = *l;
                    }
                }
                _ => {}
            }
        }
        look
    }

    pub fn to_text(&self) -> String {
        format!("theme = {}\nlayout = {}\n", key_name(self.theme.name()), key_name(self.layout.name()))
    }
}

fn key_name(name: &str) -> String {
    name.split(' ').map(|w| {
        let mut c = w.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
    }).collect()
}
