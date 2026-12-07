//! State saved between runs in the state folder, next to the Look: the Queue,
//! the Quality and the TV. Not settings: kinetube rewrites these files itself.
//! Terms match GLOSSARY.md.
//!
//! The Queue is one line per entry, fields separated by tabs:
//!
//! ```text
//! Mode  id  duration  live  views  channel  channel_url  title  resume  [more fields]
//! ```
//!
//! `Mode` is `Watch` or `Listen`, `live` is `live` or empty, and a missing
//! number or text is empty. Tabs and line breaks in text become spaces, so a
//! line always has exactly the eight fields up to `title`. Fields after
//! `title` are optional and ignored when unknown, so a newer kinetube can add
//! one without breaking an older file. `resume` is the seconds where a
//! half-watched Video starts next time; empty or missing means the
//! beginning. A first line `current = N` gives the row of the Current entry,
//! counted from 1; a file without it reads with row 1.

use std::collections::HashSet;

use crate::domain::{Mode, Quality, QueueEntry, SavedQueue, Tv, Video};

/// The value of the first `key = value` line for `key` in a saved state
/// file, trimmed. The Look, the Quality, the TV and the Queue's Current
/// entry are saved this way.
pub fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim())
}

/// The Quality as saved text: `quality = 720p`.
pub fn quality_text(quality: Quality) -> String {
    format!("quality = {}\n", quality.name())
}

/// Read a saved Quality. A missing or unknown value gives 1080p.
pub fn parse_quality(text: &str) -> Quality {
    value(text, "quality")
        .and_then(|v| Quality::ALL.into_iter().find(|q| q.name() == v))
        .unwrap_or_default()
}

/// The chosen TV as saved text: its ECP address and serial number.
pub fn tv_text(tv: &Tv) -> String {
    format!("address = {}\nserial = {}\n", tv.address, tv.serial)
}

/// Read a saved TV. A missing or damaged file gives no TV, so the next `t`
/// scans for one.
pub fn parse_tv(text: &str) -> Option<Tv> {
    let field = |key: &str| {
        value(text, key)
            .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_graphic()))
            .map(String::from)
    };
    Some(Tv { address: field("address")?, serial: field("serial")? })
}

/// The Queue as saved text, led by a `current = N` line: the row number
/// (from 1) of the Current entry. An older kinetube skips the line, because
/// it has no tabs.
pub fn queue_text(queue: &SavedQueue) -> String {
    let mut out = format!("current = {}\n", queue.current + 1);
    for QueueEntry { video: v, mode, resume } in &queue.entries {
        let fields = [
            mode_name(*mode).to_string(),
            clean(&v.id),
            v.duration.map(|d| d.to_string()).unwrap_or_default(),
            if v.live { "live".into() } else { String::new() },
            v.views.map(|n| n.to_string()).unwrap_or_default(),
            clean(v.channel.as_deref().unwrap_or("")),
            clean(v.channel_url.as_deref().unwrap_or("")),
            clean(&v.title),
            resume.map(|s| s.to_string()).unwrap_or_default(),
        ];
        out.push_str(&fields.join("\t"));
        out.push('\n');
    }
    out
}

/// Read a saved Queue. It never fails. A line that does not read as an
/// entry is dropped, so a missing or damaged file gives an empty Queue. A
/// Video on a second row (an older kinetube allowed that) keeps its first
/// row only, and a Current entry on the dropped row moves to that first
/// row. A missing or damaged Current entry, or one past one after the last
/// row, gives row 1.
pub fn parse_queue(text: &str) -> SavedQueue {
    let rows: Vec<QueueEntry> = text.lines().filter_map(parse_entry).collect();
    let current = value(text, "current")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| (1..=rows.len() + 1).contains(n))
        .map_or(0, |n| n - 1);
    let current_id = rows.get(current).map(|e| e.video.id.clone());
    let mut seen = HashSet::new();
    let entries: Vec<QueueEntry> = rows.into_iter().filter(|e| seen.insert(e.video.id.clone())).collect();
    let current = match current_id {
        Some(id) => entries.iter().position(|e| e.video.id == id).unwrap_or(0),
        None => entries.len(),
    };
    SavedQueue { entries, current }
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
    // A resume position that does not read as seconds starts at the beginning.
    let resume = f.get(8).and_then(|s| s.parse::<f64>().ok()).filter(|s| s.is_finite() && *s > 0.0);
    Some(QueueEntry { video, mode, resume })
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
