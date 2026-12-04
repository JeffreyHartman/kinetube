//! Thumbnail download and decode, cached on disk across sessions.

use anyhow::{Context, Result};
use image::DynamicImage;
use std::path::PathBuf;

fn cache_dir() -> PathBuf {
    let base = std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache"));
    base.join("kinetube").join("thumbs")
}

/// Blocking: call from `spawn_blocking`.
pub fn fetch(video_id: &str, url: &str) -> Result<DynamicImage> {
    let dir = cache_dir();
    let path = dir.join(format!("{video_id}.jpg"));
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => {
            let b = ureq::get(url)
                .call()
                .context("thumbnail request")?
                .body_mut()
                .read_to_vec()
                .context("thumbnail body")?;
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(&path, &b);
            b
        }
    };
    image::load_from_memory(&bytes).context("decoding thumbnail")
}

/// Detect how this terminal draws images. Call after `ratatui::init()`.
///
/// iTerm2 answers the Kitty graphics query but does not draw Kitty images,
/// so iTerm2 always gets its own protocol. `KINE_IMAGES` overrides detection:
/// `iterm`, `kitty`, `sixel` or `blocks`.
pub fn picker() -> ratatui_image::picker::Picker {
    use ratatui_image::picker::{Picker, ProtocolType};
    let mut picker = Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks());
    let forced = match std::env::var("KINE_IMAGES").as_deref() {
        Ok("iterm") => Some(ProtocolType::Iterm2),
        Ok("kitty") => Some(ProtocolType::Kitty),
        Ok("sixel") => Some(ProtocolType::Sixel),
        Ok("blocks") => Some(ProtocolType::Halfblocks),
        _ if std::env::var("TERM_PROGRAM").as_deref() == Ok("iTerm.app") => Some(ProtocolType::Iterm2),
        _ => None,
    };
    if let Some(p) = forced {
        picker.set_protocol_type(p);
    }
    picker
}
