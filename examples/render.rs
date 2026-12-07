//! Draw screens to an in-memory terminal and print them as text, so layout
//! changes can be checked without a real terminal. Uses test fixtures.
//!
//!     cargo run --example render

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use std::collections::HashMap;
use kinetube::app::{App, Key, LogKind, Msg, PlayerId, Saved};
use kinetube::look::Layout;
use kinetube::domain::{Feed, FoundTv, KinetubeApp, Tv};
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
    let living_room = Tv { address: "192.168.1.172:8060".into(), serial: "X026009ABC12".into() };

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

    // More Queue entries, one in Listen, after the Video Enter played.
    app.update(Msg::Key(Key::Char('j')));
    app.update(Msg::Key(Key::Char('a')));
    app.update(Msg::Key(Key::Char('j')));
    app.update(Msg::Key(Key::Char('A')));
    app.update(Msg::Key(Key::Char('5')));
    show("queue tab, the Video Enter played on row 1", &app);
    // Start the Queue at row 1: its Stream is looked up first.
    app.update(Msg::Key(Key::Char('j')));
    app.update(Msg::Key(Key::Enter));
    show("queue tab, row 2 finding its stream", &app);
    // Row 2's Stream arrives, and it plays in the middle of the Queue.
    let id = app.queue()[1].video.id.clone();
    app.update(Msg::Resolved { id, result: Ok(full_resolved.clone()) });
    show("queue tab, row 2 playing in the middle", &app);
    // Its Player closes, and row 2 stays the Current entry.
    let player = app.active_player().unwrap();
    app.update(Msg::PlayerStatus { player, result: Err("closed".into()) });
    show("queue tab, row 2 the Current entry with nothing playing", &app);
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

    // A TV Player runs; t opens the TV list.
    let saved = Saved { tv: Some(living_room.clone()), ..Default::default() };
    let (mut tv_app, _) = App::with_saved(saved);
    tv_app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(videos.clone()) });
    let id = tv_app.selected().unwrap().id.clone();
    tv_app.update(Msg::Resolved { id, result: Ok(full_resolved.clone()) });
    tv_app.update(Msg::Key(Key::Char('t')));
    tv_app.update(Msg::PlayerStarted { player: PlayerId(1), result: Ok(()) });
    tv_app.update(Msg::Key(Key::Char('t')));
    show("TV list, scanning", &tv_app);
    tv_app.update(Msg::TvsFound(vec![
        FoundTv { tv: Tv { address: "192.168.1.130:8060".into(), serial: "X0EXPRESS".into() }, name: "Roku Express".into(), app: KinetubeApp::NotInstalled },
        FoundTv { tv: living_room, name: "Living Room".into(), app: KinetubeApp::Installed },
        FoundTv { tv: Tv { address: "192.168.1.180:8060".into(), serial: "X0BEDROOM".into() }, name: "Bedroom".into(), app: KinetubeApp::Installed },
    ]));
    tv_app.update(Msg::Key(Key::Char('j')));
    show("TV list, Bedroom highlighted, Roku Express greyed out", &tv_app);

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
