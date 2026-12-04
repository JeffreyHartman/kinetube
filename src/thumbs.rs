//! Thumbnail download, cached on disk across sessions, and drawing them in
//! the terminal's image protocol.

use anyhow::{Context, Result};
use base64::Engine;
use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::Rect;
use ratatui::widgets::Widget;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::StatefulProtocol;
use std::fmt::Write;
use std::num::NonZeroU16;
use std::path::PathBuf;

fn cache_dir() -> PathBuf {
    let base = std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache"));
    base.join("kinetube").join("thumbs")
}

/// A thumbnail ready to draw.
pub enum Thumbnail {
    Iterm2(Iterm2Image),
    /// Kitty, Sixel or colored blocks, scaled by ratatui-image.
    Scaled(StatefulProtocol),
}

/// Download (or read from the cache) and prepare one thumbnail for
/// `picker`'s protocol. Blocking: call from `spawn_blocking`.
pub fn load(video_id: &str, url: &str, picker: &Picker) -> Result<Thumbnail> {
    let bytes = fetch(video_id, url)?;
    // ratatui-image wraps its output for tmux; ours does not.
    if picker.protocol_type() == ProtocolType::Iterm2 && std::env::var_os("TMUX").is_none() {
        return Ok(Thumbnail::Iterm2(Iterm2Image::new(&bytes)));
    }
    let img = image::load_from_memory(&bytes).context("decoding thumbnail")?;
    Ok(Thumbnail::Scaled(picker.new_resize_protocol(img)))
}

/// The image file, from the cache or downloaded. Its header is checked,
/// because the iTerm2 path sends it on without decoding it.
fn fetch(video_id: &str, url: &str) -> Result<Vec<u8>> {
    let dir = cache_dir();
    let path = dir.join(format!("{video_id}.jpg"));
    if let Ok(b) = std::fs::read(&path) {
        if is_image(&b) {
            return Ok(b);
        }
    }
    let b = ureq::get(url)
        .call()
        .context("thumbnail request")?
        .body_mut()
        .read_to_vec()
        .context("thumbnail body")?;
    anyhow::ensure!(is_image(&b), "thumbnail is not an image");
    // Write then rename, so an interrupted write never leaves half a file
    // in the cache.
    let tmp = dir.join(format!("{video_id}.jpg.part"));
    let _ = std::fs::create_dir_all(&dir);
    if std::fs::write(&tmp, &b).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
    Ok(b)
}

fn is_image(bytes: &[u8]) -> bool {
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .is_ok_and(|r| r.into_dimensions().is_ok())
}

/// An image file sent to iTerm2 as it is, for iTerm2 to scale to the area.
///
/// ratatui-image's iTerm2 protocol scales the image itself and sends it as
/// PNG. A 320×180 thumbnail scaled to a Retina preview is ~800 KB of PNG,
/// and writing it held up every cursor move by 200–1500 ms on the target
/// Macs. The original JPEG is ~10 KB.
pub struct Iterm2Image {
    base64: String,
    len: usize,
}

impl Iterm2Image {
    pub fn new(file: &[u8]) -> Self {
        Iterm2Image { base64: base64::engine::general_purpose::STANDARD.encode(file), len: file.len() }
    }
}

impl Widget for &Iterm2Image {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        let (w, h) = (area.width, area.height);
        let mut seq = String::with_capacity(self.base64.len() + 32 * h as usize + 128);
        // Erase what was under the image, then come back to the top row.
        for _ in 0..h {
            let _ = write!(seq, "\x1b[{w}X\x1b[1B");
        }
        let _ = write!(
            seq,
            "\x1b[{h}A\x1b]1337;File=inline=1;size={};width={w};height={h};preserveAspectRatio=1;doNotMoveCursor=1:{}\x07",
            self.len, self.base64
        );
        // The whole sequence goes in the first cell. The other cells are
        // skipped so ratatui does not draw over the image.
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                buf[(x, y)].set_diff_option(CellDiffOption::Skip);
            }
        }
        buf[(area.x, area.y)].set_symbol(&seq).set_diff_option(CellDiffOption::ForcedWidth(NonZeroU16::MIN));
    }
}

/// Detect how this terminal draws images. Call after `ratatui::init()`.
///
/// iTerm2 answers the Kitty graphics query but does not draw Kitty images,
/// so iTerm2 always gets its own protocol. `KINE_IMAGES` overrides detection:
/// `iterm`, `kitty`, `sixel` or `blocks`.
pub fn picker() -> Picker {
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
