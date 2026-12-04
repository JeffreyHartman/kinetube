//! Details from YouTube's watch page, without yt-dlp.
//!
//! A yt-dlp lookup costs 7–15 s because it solves YouTube's JavaScript
//! challenge to get Streams. Details don't need that: the watch page embeds
//! them as JSON, and one request takes under a second. See docs/adr/0003.

use crate::domain::Details;
use anyhow::{Context, Result, anyhow};
use serde_json::Value;
use std::time::Duration;

/// Blocking: call from `spawn_blocking`.
pub fn fetch(video_id: &str) -> Result<Details> {
    let url = format!("https://www.youtube.com/watch?v={video_id}&hl=en");
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .new_agent();
    let html = agent
        .get(&url)
        .header("User-Agent", "Mozilla/5.0")
        .header("Accept-Language", "en-US")
        .call()
        .context("watch page request")?
        .body_mut()
        .with_config()
        .limit(10 * 1024 * 1024)
        .read_to_string()
        .context("watch page body")?;
    parse_details(&html)
}

pub fn parse_details(html: &str) -> Result<Details> {
    let player = embedded_json(html, "ytInitialPlayerResponse = ")
        .ok_or_else(|| anyhow!("watch page has no player data"))?;
    let vd = &player["videoDetails"];
    if vd.is_null() {
        return Err(anyhow!("watch page has no video details"));
    }
    let mf = &player["microformat"]["playerMicroformatRenderer"];
    let num = |v: &Value| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64());
    Ok(Details {
        description: vd["shortDescription"].as_str().unwrap_or_default().to_string(),
        // "2026-12-03T07:00:20-08:00" → "20261203", yt-dlp's form.
        upload_date: mf["publishDate"]
            .as_str()
            .or(mf["uploadDate"].as_str())
            .and_then(|d| d.get(..10))
            .map(|d| d.replace('-', "")),
        views: num(&vd["viewCount"]),
        likes: like_count(html),
        channel: vd["author"].as_str().map(String::from),
        channel_url: vd["channelId"]
            .as_str()
            .map(|c| format!("https://www.youtube.com/channel/{c}")),
    })
}

/// Parse the JSON value that starts right after `marker`.
fn embedded_json(html: &str, marker: &str) -> Option<Value> {
    let start = html.find(marker)? + marker.len();
    serde_json::Deserializer::from_str(&html[start..]).into_iter::<Value>().next()?.ok()
}

/// The like count sits in the page's other JSON blob, `ytInitialData`, deep
/// in the button layout. Searching for the key is sturdier than its path.
fn like_count(html: &str) -> Option<u64> {
    let key = "\"likeCount\":";
    let rest = &html[html.find(key)? + key.len()..];
    let digits: String = rest.trim_start_matches('"').chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}
