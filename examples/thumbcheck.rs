//! Show what image support kinetube detects in this terminal, then draw one
//! cached thumbnail the same way the app does. Run it in the terminal you use:
//!
//!     cargo run --example thumbcheck
//!
//! Writes the detection result to /tmp/kine-thumbcheck.txt as well.

use kinetube::thumbs::Thumbnail;
use ratatui_image::{FilterType, Resize, StatefulImage};

fn main() {
    let mut terminal = ratatui::init();
    let picker = kinetube::thumbs::picker();
    let report = format!("protocol={:?} font={:?}", picker.protocol_type(), picker.font_size());
    let dir = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join(".cache/kinetube/thumbs");
    let id = std::fs::read_dir(&dir)
        .ok()
        .and_then(|mut d| d.next())
        .and_then(|e| e.ok())
        .and_then(|e| e.path().file_stem().map(|s| s.to_string_lossy().into_owned()));
    // The thumbnail is already cached, so the URL is never fetched.
    let mut thumb = id.and_then(|id| kinetube::thumbs::load(&id, "https://unused.invalid", &picker).ok());
    for _ in 0..30 {
        terminal
            .draw(|f| {
                let [top, img] = ratatui::layout::Layout::vertical([
                    ratatui::layout::Constraint::Length(2),
                    ratatui::layout::Constraint::Length(12),
                ])
                .areas(f.area());
                f.render_widget(ratatui::widgets::Paragraph::new(report.as_str()), top);
                let img = ratatui::layout::Rect { width: img.width.min(40), ..img };
                match thumb.as_mut() {
                    Some(Thumbnail::Iterm2(t)) => f.render_widget(&*t, img),
                    Some(Thumbnail::Scaled(p)) => f.render_stateful_widget(
                        StatefulImage::default().resize(Resize::Scale(Some(FilterType::Triangle))),
                        img,
                        p,
                    ),
                    None => {}
                }
            })
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    ratatui::restore();
    let _ = std::fs::write("/tmp/kine-thumbcheck.txt", &report);
    println!("{report}");
}
