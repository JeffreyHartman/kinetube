//! Draw screens to an in-memory terminal and print them as text, so layout
//! changes can be checked without a real terminal. Uses test fixtures.
//!
//!     cargo run --example render

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use std::collections::HashMap;
use kinetube::app::{App, Key, LogKind, Msg, PlayerId};
use kinetube::look::Layout;
use kinetube::domain::Feed;
use kinetube::player::Status;
use kinetube::ui::{self, View};

fn show(title: &str, app: &App) {
    let mut term = Terminal::new(TestBackend::new(110, 24)).unwrap();
    let mut view = View { thumbs: HashMap::new(), frame: 3, cell_aspect: 2.0 };
    term.draw(|f| ui::draw(f, app, &mut view)).unwrap();
    println!("── {title} ──");
    let buf = term.backend().buffer();
    for y in 0..buf.area.height {
        let line: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
        println!("{}", line.trim_end());
    }
}

fn main() {
    let feed = std::fs::read_to_string("tests/fixtures/search_flat.json").unwrap();
    let videos = kinetube::ytdlp::parse_feed(&feed).unwrap();
    let full = std::fs::read_to_string("tests/fixtures/video_full.json").unwrap();
    let resolved = kinetube::ytdlp::parse_resolved(&full).unwrap();
    let full_resolved = resolved.clone();

    let (mut app, _) = App::new();
    show("loading", &app);

    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(videos.clone()) });
    // Nothing plays yet: a starts the Queue, and its Stream is looked up.
    app.update(Msg::Key(Key::Char('a')));
    app.update(Msg::Key(Key::Char('5')));
    show("queue tab, no player, first entry finding its stream", &app);
    app.update(Msg::Key(Key::Char('d')));
    app.update(Msg::Key(Key::Char('1')));

    app.update(Msg::Key(Key::Char('j')));
    let id = app.selected().unwrap().id.clone();
    app.update(Msg::Resolved { id, result: Ok(resolved) });
    app.update(Msg::Key(Key::Enter));
    app.update(Msg::PlayerStarted { player: PlayerId(1), result: Ok(()) });
    app.update(Msg::PlayerStatus {
        player: PlayerId(1),
        result: Ok(Status {
            title: Some(videos[1].title.clone()),
            position: Some(83.0),
            duration: Some(3725.0),
            ..Default::default()
        }),
    });
    show("home, details loaded, playing", &app);

    app.update(Msg::Key(Key::Char('/')));
    for c in "lofi".chars() {
        app.update(Msg::Key(Key::Char(c)));
    }
    show("filtering", &app);
    app.update(Msg::Key(Key::Esc));

    // More Queue entries, one in Listen, while a Video played right away.
    app.update(Msg::Key(Key::Char('j')));
    app.update(Msg::Key(Key::Char('a')));
    app.update(Msg::Key(Key::Char('j')));
    app.update(Msg::Key(Key::Char('A')));
    app.update(Msg::Key(Key::Char('5')));
    show("queue tab, a Video played right away", &app);
    // Start the Queue at row 1: its Stream is looked up first.
    app.update(Msg::Key(Key::Char('j')));
    app.update(Msg::Key(Key::Enter));
    show("queue tab, row 2 finding its stream", &app);
    app.update(Msg::Key(Key::Char('C')));
    show("queue tab, asking before it clears", &app);
    app.update(Msg::Key(Key::Esc));

    app.update(Msg::Key(Key::Char('?')));
    show("help", &app);
    app.update(Msg::Key(Key::Esc));

    // A Video that tops out at 720p plays; the picker notes 1080p.
    app.update(Msg::Key(Key::Char('1')));
    app.update(Msg::Key(Key::Char('G')));
    let id = app.selected().unwrap().id.clone();
    let mut low = full_resolved.clone();
    low.watch.retain(|w| w.height <= 720);
    app.update(Msg::Resolved { id, result: Ok(low) });
    app.update(Msg::Key(Key::Enter));
    app.update(Msg::Key(Key::Char('Q')));
    app.update(Msg::Key(Key::Char('j')));
    show("quality picker, a Video that tops out at 720p", &app);
    app.update(Msg::Key(Key::Esc));

    // Every other Layout, on Home with a few Log lines.
    app.update(Msg::Key(Key::Char('1')));
    for (text, kind) in [
        ("feed Home: 5 videos in 4.3s", LogKind::Ok),
        ("details jfKfPfyJRdk: watch page 704 ms", LogKind::Ok),
        ("player 1 → load Watch “Next up”", LogKind::Info),
    ] {
        app.update(Msg::Log { text: text.into(), kind });
    }
    for _ in 1..Layout::ALL.len() {
        app.update(Msg::Key(Key::Char('L')));
        show(&format!("layout {}", app.look().layout.name()), &app);
    }
}
