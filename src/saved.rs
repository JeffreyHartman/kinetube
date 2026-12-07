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
//! one without breaking an older file. A first line `current = N` gives the
//! row of the Current entry; a file without it reads with row 1. `resume` is the seconds where a
//! half-watched Video starts next time; empty or missing means the beginning.

use crate::domain::{Mode, Quality, QueueEntry, Tv, Video};

/// The value of the first `key = value` line for `key` in a saved state
/// file, trimmed. The Look, the Quality and the TV are saved this way.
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
/// (from 1) of the Current entry. `current` counts rows from 0 and can be
/// one past the last row, where a Queue that ran out stopped. An older
/// kinetube skips the line, because it has no tabs.
pub fn queue_text(queue: &[QueueEntry], current: usize) -> String {
    let mut out = format!("current = {}\n", current + 1);
    for QueueEntry { video: v, mode, resume } in queue {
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

/// Read a saved Queue. A line that does not read as an entry is dropped, so
/// a missing or damaged file gives an empty Queue and never fails.
pub fn parse_queue(text: &str) -> Vec<QueueEntry> {
    text.lines().filter_map(parse_entry).collect()
}

/// Read the Current entry of a saved Queue, as a row counted from 0. A file
/// with no record, or a record that is damaged or past one after the last
/// row, gives row 1 (0). It never fails.
pub fn parse_current(text: &str) -> usize {
    let rows = parse_queue(text).len();
    value(text, "current")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| (1..=rows + 1).contains(n))
        .map_or(0, |n| n - 1)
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
