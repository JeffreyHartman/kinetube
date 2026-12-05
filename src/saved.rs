//! State saved between runs in the state folder, next to the Look. Not
//! settings: kinetube rewrites these files itself. Terms match GLOSSARY.md.
//!
//! The Queue is one line per entry, fields separated by tabs:
//!
//! ```text
//! Mode  id  duration  live  views  channel  channel_url  title  [more fields]
//! ```
//!
//! `Mode` is `Watch` or `Listen`, `live` is `live` or empty, and a missing
//! number or text is empty. Tabs and line breaks in text become spaces, so a
//! line always has exactly these eight fields before any later ones. Fields
//! after `title` are optional and ignored when unknown, so a newer kinetube
//! can add one (a resume position, say) without breaking an older file.

use crate::app::QueueEntry;
use crate::domain::{Mode, Video};

/// The Queue as saved text.
pub fn queue_text(queue: &[QueueEntry]) -> String {
    let mut out = String::new();
    for QueueEntry { video: v, mode } in queue {
        let fields = [
            mode_name(*mode).to_string(),
            clean(&v.id),
            v.duration.map(|d| d.to_string()).unwrap_or_default(),
            if v.live { "live".into() } else { String::new() },
            v.views.map(|n| n.to_string()).unwrap_or_default(),
            clean(v.channel.as_deref().unwrap_or("")),
            clean(v.channel_url.as_deref().unwrap_or("")),
            clean(&v.title),
        ];
        out.push_str(&fields.join("\t"));
        out.push('\n');
    }
    out
}

/// Read a saved Queue. A line that does not read as an entry is dropped, so
/// a missing or damaged file gives an empty Queue and never fails.
pub fn parse_queue(text: &str) -> Vec<QueueEntry> {
    text.lines().filter_map(parse_entry).collect()
}

fn parse_entry(line: &str) -> Option<QueueEntry> {
    let f: Vec<&str> = line.split('\t').collect();
    if f.len() < 8 {
        return None;
    }
    let mode = match f[0] {
        "Watch" => Mode::Watch,
        "Listen" => Mode::Listen,
        _ => return None,
    };
    let id = f[1];
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    let video = Video {
        id: id.into(),
        duration: number(f[2])?,
        live: match f[3] {
            "live" => true,
            "" => false,
            _ => return None,
        },
        views: number(f[4])?,
        channel: text(f[5]),
        channel_url: text(f[6]),
        title: f[7].into(),
    };
    Some(QueueEntry { video, mode })
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Watch => "Watch",
        Mode::Listen => "Listen",
    }
}

/// `Some(None)` for an empty field, `None` for one that is not a number.
fn number(field: &str) -> Option<Option<u64>> {
    if field.is_empty() { Some(None) } else { field.parse().ok().map(Some) }
}

fn text(field: &str) -> Option<String> {
    (!field.is_empty()).then(|| field.to_string())
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}
