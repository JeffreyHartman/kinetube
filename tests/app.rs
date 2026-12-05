use kinetube::app::{App, Effect, Key, ListState, Msg, Tab};
use kinetube::domain::{Feed, Video};

fn video(id: &str, title: &str, channel: &str) -> Video {
    Video {
        id: id.into(),
        title: title.into(),
        channel: Some(channel.into()),
        channel_url: Some(format!("https://www.youtube.com/channel/UC{channel}")),
        duration: Some(300),
        ..Default::default()
    }
}

fn three() -> Vec<Video> {
    vec![
        video("a1", "Lofi beats to study to", "Lofi Girl"),
        video("b2", "Rainy jazz cafe", "Cafe Music"),
        video("c3", "Synthwave for coding", "Neon"),
    ]
}

/// App with Home loaded with three videos.
fn home_loaded() -> App {
    let (mut app, _) = App::new();
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(three()) });
    app
}

fn press(app: &mut App, keys: &str) -> Vec<Effect> {
    let mut out = vec![];
    for c in keys.chars() {
        out.extend(app.update(Msg::Key(Key::Char(c))));
    }
    out
}

fn selected_id(app: &App) -> Option<String> {
    app.selected().map(|v| v.id.clone())
}

// ---- startup, tabs, feeds -------------------------------------------------

#[test]
fn starting_loads_home() {
    let (app, effects) = App::new();
    assert_eq!(app.tab(), Tab::Home);
    assert_eq!(effects, vec![Effect::LoadFeed(Feed::Home)]);
    assert_eq!(app.list_state(), ListState::Loading);
}

#[test]
fn a_loaded_feed_selects_its_first_video_and_fetches_its_thumbnail() {
    let (mut app, _) = App::new();
    let effects = app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(three()) });
    assert_eq!(app.list_state(), ListState::Ready);
    assert_eq!(selected_id(&app).as_deref(), Some("a1"));
    assert!(effects.contains(&Effect::FetchThumbnail("a1".into())));
}

#[test]
fn switching_tabs_loads_a_feed_once() {
    let mut app = home_loaded();
    assert_eq!(press(&mut app, "2"), vec![Effect::LoadFeed(Feed::Subscriptions)]);
    assert_eq!(app.tab(), Tab::Subscriptions);
    assert_eq!(app.list_state(), ListState::Loading);
    press(&mut app, "1");
    assert_eq!(press(&mut app, "2"), vec![], "already loading: no second request");
    assert_eq!(press(&mut app, "4"), vec![Effect::LoadFeed(Feed::WatchLater)]);
}

#[test]
fn refresh_reloads_the_current_feed() {
    let mut app = home_loaded();
    assert_eq!(press(&mut app, "r"), vec![Effect::LoadFeed(Feed::Home)]);
}

#[test]
fn a_failed_feed_shows_the_error() {
    let (mut app, _) = App::new();
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Err("no cookies".into()) });
    assert_eq!(app.list_state(), ListState::Failed("no cookies".into()));
}

#[test]
fn a_feed_arriving_for_another_tab_lands_in_that_tab() {
    let (mut app, _) = App::new();
    press(&mut app, "2");
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(three()) });
    assert_eq!(app.tab(), Tab::Subscriptions);
    assert_eq!(app.list_state(), ListState::Loading);
    press(&mut app, "1");
    assert_eq!(selected_id(&app).as_deref(), Some("a1"));
}

#[test]
fn cursor_moves_and_stops_at_the_ends() {
    let mut app = home_loaded();
    press(&mut app, "k");
    assert_eq!(selected_id(&app).as_deref(), Some("a1"));
    press(&mut app, "jj");
    assert_eq!(selected_id(&app).as_deref(), Some("c3"));
    press(&mut app, "j");
    assert_eq!(selected_id(&app).as_deref(), Some("c3"));
    press(&mut app, "g");
    assert_eq!(selected_id(&app).as_deref(), Some("a1"));
    press(&mut app, "G");
    assert_eq!(selected_id(&app).as_deref(), Some("c3"));
    app.update(Msg::Key(Key::Up));
    assert_eq!(selected_id(&app).as_deref(), Some("b2"));
}

#[test]
fn moving_fetches_the_new_thumbnail_once() {
    let mut app = home_loaded();
    assert_eq!(press(&mut app, "j"), vec![Effect::FetchThumbnail("b2".into())]);
    press(&mut app, "k");
    assert_eq!(press(&mut app, "j"), vec![], "b2 already requested");
}

#[test]
fn q_quits() {
    let mut app = home_loaded();
    press(&mut app, "q");
    assert!(app.should_quit());
}

// ---- Filter and Search ----------------------------------------------------

use kinetube::app::InputMode;

fn type_text(app: &mut App, text: &str) -> Vec<Effect> {
    let mut out = vec![];
    for c in text.chars() {
        out.extend(app.update(Msg::Key(Key::Char(c))));
    }
    out
}

fn visible_ids(app: &App) -> Vec<String> {
    app.visible().iter().map(|v| v.id.clone()).collect()
}

#[test]
fn filter_narrows_the_list_as_you_type() {
    let mut app = home_loaded();
    press(&mut app, "/");
    assert_eq!(app.input_mode(), InputMode::Filter);
    let fx = type_text(&mut app, "jazz");
    assert_eq!(visible_ids(&app), vec!["b2"]);
    assert_eq!(selected_id(&app).as_deref(), Some("b2"));
    assert_eq!(fx, vec![Effect::FetchThumbnail("b2".into())]);
    assert!(fx.iter().all(|e| !matches!(e, Effect::LoadFeed(_))), "a Filter never asks YouTube");
}

#[test]
fn filter_matches_channel_names_and_is_fuzzy() {
    let mut app = home_loaded();
    press(&mut app, "/");
    type_text(&mut app, "neon");
    assert_eq!(visible_ids(&app), vec!["c3"]);
    app.update(Msg::Key(Key::Esc));
    press(&mut app, "/");
    type_text(&mut app, "lbts"); // Lofi BeaTS
    assert_eq!(visible_ids(&app), vec!["a1"]);
}

#[test]
fn letters_typed_into_a_filter_are_text_not_commands() {
    let mut app = home_loaded();
    press(&mut app, "/");
    type_text(&mut app, "q2");
    assert!(!app.should_quit());
    assert_eq!(app.tab(), Tab::Home);
    assert_eq!(app.input(), "q2");
}

#[test]
fn enter_keeps_the_filter_and_esc_clears_it() {
    let mut app = home_loaded();
    press(&mut app, "/");
    type_text(&mut app, "jazz");
    app.update(Msg::Key(Key::Enter));
    assert_eq!(app.input_mode(), InputMode::Normal);
    assert_eq!(visible_ids(&app), vec!["b2"]);
    app.update(Msg::Key(Key::Esc));
    assert_eq!(visible_ids(&app), vec!["a1", "b2", "c3"]);
    assert_eq!(selected_id(&app).as_deref(), Some("b2"), "selection survives clearing");
}

#[test]
fn backspace_widens_the_filter() {
    let mut app = home_loaded();
    press(&mut app, "/");
    type_text(&mut app, "jazzx");
    assert!(visible_ids(&app).is_empty());
    assert_eq!(app.selected(), None);
    app.update(Msg::Key(Key::Backspace));
    assert_eq!(visible_ids(&app), vec!["b2"]);
}

#[test]
fn search_opens_the_search_tab_and_asks_youtube() {
    let mut app = home_loaded();
    press(&mut app, "s");
    assert_eq!(app.tab(), Tab::Search);
    assert_eq!(app.input_mode(), InputMode::Search);
    type_text(&mut app, "lofi");
    let fx = app.update(Msg::Key(Key::Enter));
    assert_eq!(fx, vec![Effect::LoadFeed(Feed::Search("lofi".into()))]);
    assert_eq!(app.input_mode(), InputMode::Normal);
    assert_eq!(app.list_state(), ListState::Loading);
}

#[test]
fn esc_cancels_a_search_without_asking_youtube() {
    let mut app = home_loaded();
    press(&mut app, "s");
    type_text(&mut app, "lofi");
    assert_eq!(app.update(Msg::Key(Key::Esc)), vec![]);
    assert_eq!(app.input_mode(), InputMode::Normal);
    assert_eq!(app.list_state(), ListState::Empty);
}

#[test]
fn a_new_search_replaces_the_old_results() {
    let mut app = home_loaded();
    press(&mut app, "s");
    type_text(&mut app, "lofi");
    app.update(Msg::Key(Key::Enter));
    press(&mut app, "s");
    type_text(&mut app, "jazz");
    app.update(Msg::Key(Key::Enter));
    // The first search finishing late must not overwrite the second.
    app.update(Msg::FeedLoaded { feed: Feed::Search("lofi".into()), result: Ok(three()) });
    assert_eq!(app.list_state(), ListState::Loading);
    app.update(Msg::FeedLoaded {
        feed: Feed::Search("jazz".into()),
        result: Ok(vec![video("j9", "Jazz", "X")]),
    });
    assert_eq!(visible_ids(&app), vec!["j9"]);
}

// ---- Prefetch, play, Queue, Players ----------------------------------------

use kinetube::app::{DetailsState, PlayerId};
use kinetube::domain::{Details, Mode, Resolved};
use kinetube::player::{Placement, Status};

const P1: PlayerId = PlayerId(1);
const P2: PlayerId = PlayerId(2);

fn resolved(id: &str) -> Resolved {
    Resolved {
        details: Details { description: format!("about {id}"), ..Default::default() },
        watch: Some(format!("https://stream.test/{id}/watch")),
        listen: Some(format!("https://stream.test/{id}/listen")),
    }
}

/// The cursor rests this many Ticks (1.5 s) before a Prefetch starts.
const PREFETCH_REST: usize = 15;

fn tick(app: &mut App, n: usize) -> Vec<Effect> {
    let mut out = vec![];
    for _ in 0..n {
        out.extend(app.update(Msg::Tick));
    }
    out
}

/// Only the Stream lookups among `fx`, Prefetches included.
fn resolves(fx: Vec<Effect>) -> Vec<Effect> {
    fx.into_iter().filter(|e| matches!(e, Effect::Resolve(_) | Effect::Prefetch(_))).collect()
}

fn resolve_ok(app: &mut App, id: &str) -> Vec<Effect> {
    app.update(Msg::Resolved { id: id.into(), result: Ok(resolved(id)) })
}

fn key(app: &mut App, k: Key) -> Vec<Effect> {
    app.update(Msg::Key(k))
}

fn start(player: PlayerId, id: &str, title: &str, mode: Mode) -> Effect {
    let kind = if mode == Mode::Watch { "watch" } else { "listen" };
    Effect::StartPlayer {
        player,
        stream: format!("https://stream.test/{id}/{kind}"),
        title: title.into(),
        mode,
    }
}

fn load(player: PlayerId, id: &str, title: &str, mode: Mode, at: Placement) -> Effect {
    let kind = if mode == Mode::Watch { "watch" } else { "listen" };
    Effect::Load {
        player,
        stream: format!("https://stream.test/{id}/{kind}"),
        title: title.into(),
        mode,
        at,
    }
}

/// Home loaded, a1 resolved, Player 1 running a1.
fn playing_a1() -> App {
    let mut app = home_loaded();
    resolve_ok(&mut app, "a1");
    key(&mut app, Key::Enter);
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    app
}

#[test]
fn prefetch_starts_once_the_cursor_rests() {
    let mut app = home_loaded();
    assert_eq!(resolves(tick(&mut app, PREFETCH_REST - 1)), vec![], "still scrolling");
    assert_eq!(resolves(tick(&mut app, 1)), vec![Effect::Prefetch("a1".into())]);
    assert_eq!(app.details("a1"), DetailsState::Loading);
    assert_eq!(resolves(tick(&mut app, 10)), vec![], "one request per Video");
}

#[test]
fn scrolling_past_videos_does_not_prefetch_them() {
    let mut app = home_loaded();
    tick(&mut app, PREFETCH_REST - 1);
    press(&mut app, "j");
    tick(&mut app, PREFETCH_REST - 1);
    press(&mut app, "j");
    let fx = tick(&mut app, PREFETCH_REST);
    assert_eq!(resolves(fx), vec![Effect::Prefetch("c3".into())]);
}

#[test]
fn a_prefetch_the_cursor_left_is_cancelled_before_the_next_one_starts() {
    let mut app = home_loaded();
    tick(&mut app, PREFETCH_REST); // a1 in flight
    press(&mut app, "j");
    assert_eq!(resolves(tick(&mut app, PREFETCH_REST - 1)), vec![], "still scrolling");
    let fx = tick(&mut app, 1);
    let lookups: Vec<_> = fx
        .into_iter()
        .filter(|e| matches!(e, Effect::CancelPrefetch(_) | Effect::Prefetch(_)))
        .collect();
    assert_eq!(lookups, vec![Effect::CancelPrefetch("a1".into()), Effect::Prefetch("b2".into())]);
    resolve_ok(&mut app, "b2");
    press(&mut app, "k");
    assert_eq!(
        resolves(tick(&mut app, PREFETCH_REST)),
        vec![Effect::Prefetch("a1".into())],
        "a1 starts over"
    );
}

#[test]
fn coming_back_to_the_prefetching_video_keeps_its_prefetch() {
    let mut app = home_loaded();
    tick(&mut app, PREFETCH_REST);
    press(&mut app, "j");
    tick(&mut app, 3);
    press(&mut app, "k");
    let fx = tick(&mut app, PREFETCH_REST);
    assert!(!fx.contains(&Effect::CancelPrefetch("a1".into())));
    assert_eq!(resolves(fx), vec![]);
}

#[test]
fn looking_at_the_queue_tab_keeps_the_prefetch() {
    let mut app = home_loaded();
    tick(&mut app, PREFETCH_REST);
    press(&mut app, "5");
    let fx = tick(&mut app, PREFETCH_REST);
    assert!(!fx.contains(&Effect::CancelPrefetch("a1".into())), "no other Video was chosen");
    press(&mut app, "1");
    assert_eq!(resolves(tick(&mut app, PREFETCH_REST)), vec![], "a1 is still in flight");
}

#[test]
fn a_prefetch_that_play_is_waiting_for_is_never_cancelled() {
    let mut app = home_loaded();
    tick(&mut app, PREFETCH_REST);
    key(&mut app, Key::Enter);
    press(&mut app, "j");
    let fx = tick(&mut app, PREFETCH_REST);
    assert!(!fx.contains(&Effect::CancelPrefetch("a1".into())));
    assert_eq!(resolves(fx), vec![], "b2 waits: only one Prefetch at a time");
    assert_eq!(
        resolve_ok(&mut app, "a1"),
        vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]
    );
}

#[test]
fn details_appear_once_resolved() {
    let mut app = home_loaded();
    assert_eq!(app.details("a1"), DetailsState::Unknown);
    resolve_ok(&mut app, "a1");
    match app.details("a1") {
        DetailsState::Ready(d) => assert_eq!(d.description, "about a1"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn enter_on_a_resolved_video_starts_a_player() {
    let mut app = home_loaded();
    resolve_ok(&mut app, "a1");
    assert_eq!(
        key(&mut app, Key::Enter),
        vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]
    );
}

#[test]
fn enter_before_the_stream_is_known_plays_when_it_arrives() {
    let mut app = home_loaded();
    assert_eq!(key(&mut app, Key::Enter), vec![Effect::Resolve("a1".into())]);
    assert_eq!(
        resolve_ok(&mut app, "a1"),
        vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]
    );
}

#[test]
fn enter_during_a_prefetch_waits_for_it_instead_of_asking_twice() {
    let mut app = home_loaded();
    tick(&mut app, PREFETCH_REST);
    assert_eq!(key(&mut app, Key::Enter), vec![]);
    assert_eq!(
        resolve_ok(&mut app, "a1"),
        vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]
    );
}

#[test]
fn with_a_player_open_enter_replaces_what_it_plays() {
    let mut app = playing_a1();
    press(&mut app, "j");
    resolve_ok(&mut app, "b2");
    assert_eq!(
        key(&mut app, Key::Enter),
        vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch, Placement::Now)]
    );
}

#[test]
fn a_adds_to_the_active_players_queue() {
    let mut app = playing_a1();
    press(&mut app, "j");
    resolve_ok(&mut app, "b2");
    assert_eq!(
        press(&mut app, "a"),
        vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch, Placement::Queue)]
    );
}

#[test]
fn adding_to_the_queue_with_no_player_starts_one() {
    let mut app = home_loaded();
    resolve_ok(&mut app, "a1");
    assert_eq!(press(&mut app, "a"), vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]);
}

#[test]
fn l_listens_and_capital_a_queues_audio_only() {
    let mut app = home_loaded();
    resolve_ok(&mut app, "a1");
    assert_eq!(press(&mut app, "l"), vec![start(P1, "a1", "Lofi beats to study to", Mode::Listen)]);
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "j");
    resolve_ok(&mut app, "b2");
    assert_eq!(
        press(&mut app, "A"),
        vec![load(P1, "b2", "Rainy jazz cafe", Mode::Listen, Placement::Queue)]
    );
}

#[test]
fn capital_p_opens_another_player_which_becomes_active() {
    let mut app = playing_a1();
    press(&mut app, "j");
    resolve_ok(&mut app, "b2");
    assert_eq!(press(&mut app, "P"), vec![start(P2, "b2", "Rainy jazz cafe", Mode::Watch)]);
    app.update(Msg::PlayerStarted { player: P2, result: Ok(()) });
    assert_eq!(app.active_player(), Some(P2));
    assert_eq!(press(&mut app, " "), vec![Effect::TogglePause(P2)]);
    press(&mut app, "p");
    assert_eq!(app.active_player(), Some(P1), "p cycles the Active Player");
}

#[test]
fn a_later_play_now_replaces_an_earlier_one_still_waiting() {
    let mut app = home_loaded();
    key(&mut app, Key::Enter); // a1, not resolved
    press(&mut app, "j");
    key(&mut app, Key::Enter); // b2, not resolved
    assert_eq!(resolve_ok(&mut app, "a1"), vec![], "superseded by b2");
    assert_eq!(resolve_ok(&mut app, "b2"), vec![start(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
}

#[test]
fn queued_videos_waiting_on_streams_all_get_added_in_order() {
    let mut app = playing_a1();
    press(&mut app, "j");
    press(&mut app, "a"); // b2
    press(&mut app, "j");
    press(&mut app, "a"); // c3
    let mut fx = resolve_ok(&mut app, "c3");
    fx.extend(resolve_ok(&mut app, "b2"));
    assert_eq!(
        fx,
        vec![
            load(P1, "b2", "Rainy jazz cafe", Mode::Watch, Placement::Queue),
            load(P1, "c3", "Synthwave for coding", Mode::Watch, Placement::Queue),
        ],
        "Queue order follows key presses, not lookup speed"
    );
}

#[test]
fn a_failed_lookup_explains_itself_and_plays_nothing() {
    let mut app = home_loaded();
    key(&mut app, Key::Enter);
    let fx = app.update(Msg::Resolved { id: "a1".into(), result: Err("Video unavailable".into()) });
    assert_eq!(fx, vec![]);
    assert!(app.message().unwrap().contains("Video unavailable"));
    assert_eq!(app.details("a1"), DetailsState::Failed("Video unavailable".into()));
}

#[test]
fn a_video_without_a_playable_stream_says_so() {
    let mut app = home_loaded();
    app.update(Msg::Resolved {
        id: "a1".into(),
        result: Ok(Resolved { watch: None, ..resolved("a1") }),
    });
    assert_eq!(key(&mut app, Key::Enter), vec![]);
    assert!(app.message().unwrap().contains("no playable"));
}

#[test]
fn streams_older_than_four_hours_are_looked_up_again() {
    let mut app = home_loaded();
    resolve_ok(&mut app, "a1");
    tick(&mut app, 4 * 60 * 60 * 10 + 1);
    let fx = key(&mut app, Key::Enter);
    assert_eq!(fx, vec![Effect::Resolve("a1".into())]);
}

#[test]
fn transport_keys_go_to_the_active_player() {
    let mut app = playing_a1();
    assert_eq!(press(&mut app, " "), vec![Effect::TogglePause(P1)]);
    assert_eq!(press(&mut app, "n"), vec![Effect::Next(P1)]);
    assert_eq!(key(&mut app, Key::Left), vec![Effect::Seek(P1, -10.0)]);
    assert_eq!(key(&mut app, Key::Right), vec![Effect::Seek(P1, 10.0)]);
}

#[test]
fn transport_keys_do_nothing_without_a_player() {
    let mut app = home_loaded();
    assert_eq!(press(&mut app, " n"), vec![]);
}

#[test]
fn the_active_player_is_polled_for_now_playing() {
    let mut app = playing_a1();
    let fx = tick(&mut app, 5);
    assert!(fx.contains(&Effect::PollStatus(P1)));
    let status = Status { title: Some("Lofi".into()), position: Some(3.0), ..Default::default() };
    app.update(Msg::PlayerStatus { player: P1, result: Ok(status.clone()) });
    assert_eq!(app.now_playing(), Some(&status));
}

#[test]
fn a_closed_player_is_forgotten_and_the_next_one_takes_over() {
    let mut app = playing_a1();
    press(&mut app, "j");
    resolve_ok(&mut app, "b2");
    press(&mut app, "P");
    app.update(Msg::PlayerStarted { player: P2, result: Ok(()) });
    app.update(Msg::PlayerStatus { player: P2, result: Err("closed".into()) });
    assert_eq!(app.active_player(), Some(P1));
    app.update(Msg::PlayerStatus { player: P1, result: Err("closed".into()) });
    assert_eq!(app.active_player(), None);
    assert_eq!(app.now_playing(), None);
    resolve_ok(&mut app, "c3");
    press(&mut app, "j");
    assert!(matches!(key(&mut app, Key::Enter)[..], [Effect::StartPlayer { player: PlayerId(3), .. }]));
}

#[test]
fn a_player_that_fails_to_start_explains_itself() {
    let mut app = home_loaded();
    resolve_ok(&mut app, "a1");
    key(&mut app, Key::Enter);
    app.update(Msg::PlayerStarted { player: P1, result: Err("IINA missing".into()) });
    assert_eq!(app.active_player(), None);
    assert!(app.message().unwrap().contains("IINA missing"));
}

#[test]
fn queue_tab_shows_the_active_players_queue_and_controls_it() {
    let mut app = playing_a1();
    app.update(Msg::PlayerStatus {
        player: P1,
        result: Ok(Status {
            queue: vec!["Song A".into(), "Song B".into(), "Song C".into()],
            queue_pos: Some(0),
            ..Default::default()
        }),
    });
    press(&mut app, "5");
    assert_eq!(app.tab(), Tab::Queue);
    assert_eq!(app.queue(), &["Song A".to_string(), "Song B".into(), "Song C".into()]);
    press(&mut app, "jj");
    assert_eq!(app.cursor(), 2);
    assert_eq!(key(&mut app, Key::Enter), vec![Effect::PlayIndex(P1, 2)]);
    assert_eq!(press(&mut app, "d"), vec![Effect::RemoveIndex(P1, 2)]);
}

#[test]
fn o_opens_and_y_copies_the_selected_videos_page() {
    let mut app = home_loaded();
    let url = "https://www.youtube.com/watch?v=a1".to_string();
    assert_eq!(press(&mut app, "o"), vec![Effect::OpenUrl(url.clone())]);
    assert_eq!(press(&mut app, "y"), vec![Effect::CopyText(url)]);
}

// ---- Channels and help --------------------------------------------------------

#[test]
fn c_opens_the_selected_videos_channel() {
    let mut app = home_loaded();
    press(&mut app, "j");
    let fx = press(&mut app, "c");
    let feed = Feed::Channel {
        name: "Cafe Music".into(),
        url: "https://www.youtube.com/channel/UCCafe Music".into(),
        query: None,
    };
    assert_eq!(fx, vec![Effect::LoadFeed(feed.clone())]);
    assert_eq!(app.tab(), Tab::Channel);
    assert_eq!(app.feed_of(Tab::Channel), Some(&feed));
}

#[test]
fn search_on_a_channel_tab_searches_that_channel() {
    let mut app = home_loaded();
    press(&mut app, "c");
    app.update(Msg::FeedLoaded {
        feed: Feed::Channel {
            name: "Lofi Girl".into(),
            url: "https://www.youtube.com/channel/UCLofi Girl".into(),
            query: None,
        },
        result: Ok(three()),
    });
    press(&mut app, "s");
    assert_eq!(app.tab(), Tab::Channel, "stays on the Channel");
    type_text(&mut app, "rain");
    let fx = app.update(Msg::Key(Key::Enter));
    assert_eq!(
        fx,
        vec![Effect::LoadFeed(Feed::Channel {
            name: "Lofi Girl".into(),
            url: "https://www.youtube.com/channel/UCLofi Girl".into(),
            query: Some("rain".into()),
        })]
    );
}

#[test]
fn search_on_an_empty_channel_tab_is_a_normal_search() {
    let mut app = home_loaded();
    press(&mut app, "6s");
    assert_eq!(app.tab(), Tab::Search);
}

#[test]
fn channel_comes_from_details_when_the_feed_lacks_it() {
    let (mut app, _) = App::new();
    let bare = Video { id: "z9".into(), title: "Bare".into(), ..Default::default() };
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(vec![bare]) });
    assert_eq!(press(&mut app, "c"), vec![]);
    assert!(app.message().is_some(), "explains why nothing happened");
    let mut r = resolved("z9");
    r.details.channel = Some("Found".into());
    r.details.channel_url = Some("https://www.youtube.com/channel/UCfound".into());
    app.update(Msg::Resolved { id: "z9".into(), result: Ok(r) });
    assert_eq!(
        press(&mut app, "c"),
        vec![Effect::LoadFeed(Feed::Channel {
            name: "Found".into(),
            url: "https://www.youtube.com/channel/UCfound".into(),
            query: None,
        })]
    );
}

#[test]
fn question_mark_opens_help_and_any_key_closes_it() {
    let mut app = home_loaded();
    press(&mut app, "?");
    assert!(app.help_open());
    assert_eq!(press(&mut app, "q"), vec![]);
    assert!(!app.help_open());
    assert!(!app.should_quit(), "the closing key does nothing else");
}

#[test]
fn queue_entries_not_yet_played_show_their_titles_not_stream_urls() {
    // mpv only learns an entry's title once it plays; until then the Queue
    // lists the Stream URL.
    let mut app = playing_a1();
    press(&mut app, "j");
    resolve_ok(&mut app, "b2");
    press(&mut app, "a");
    app.update(Msg::PlayerStatus {
        player: P1,
        result: Ok(Status {
            queue: vec!["Lofi beats to study to".into(), "https://stream.test/b2/watch".into()],
            queue_pos: Some(0),
            ..Default::default()
        }),
    });
    assert_eq!(app.queue(), vec!["Lofi beats to study to".to_string(), "Rainy jazz cafe".into()]);
}

// ---- Details from the watch page -------------------------------------------

fn details_fetches(fx: &[Effect]) -> Vec<&Effect> {
    fx.iter().filter(|e| matches!(e, Effect::FetchDetails(_))).collect()
}

#[test]
fn details_are_fetched_shortly_after_the_cursor_rests_before_the_stream_lookup() {
    let mut app = home_loaded();
    assert!(details_fetches(&tick(&mut app, 1)).is_empty());
    let fx = tick(&mut app, 1);
    assert_eq!(details_fetches(&fx), vec![&Effect::FetchDetails("a1".into())]);
    assert_eq!(resolves(fx), vec![], "stream lookup waits longer");
    assert_eq!(app.details("a1"), DetailsState::Loading);
    assert!(details_fetches(&tick(&mut app, 10)).is_empty(), "one fetch per Video");
}

#[test]
fn scrolling_quickly_fetches_no_details() {
    let mut app = home_loaded();
    tick(&mut app, 1);
    press(&mut app, "j");
    tick(&mut app, 1);
    press(&mut app, "j");
    let fx = tick(&mut app, 2);
    assert_eq!(details_fetches(&fx), vec![&Effect::FetchDetails("c3".into())]);
}

#[test]
fn fetched_details_show_before_the_stream_is_known() {
    let mut app = home_loaded();
    tick(&mut app, 4);
    let d = Details { description: "from the page".into(), ..Default::default() };
    app.update(Msg::DetailsLoaded { id: "a1".into(), result: Ok(d.clone()) });
    assert_eq!(app.details("a1"), DetailsState::Ready(d));
}

#[test]
fn if_the_page_fetch_fails_details_still_come_from_the_stream_lookup() {
    let mut app = home_loaded();
    tick(&mut app, PREFETCH_REST);
    app.update(Msg::DetailsLoaded { id: "a1".into(), result: Err("blocked".into()) });
    assert_eq!(app.details("a1"), DetailsState::Loading, "stream lookup still running");
    resolve_ok(&mut app, "a1");
    match app.details("a1") {
        DetailsState::Ready(d) => assert_eq!(d.description, "about a1"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn channel_can_come_from_fetched_details() {
    let (mut app, _) = App::new();
    let bare = Video { id: "z9".into(), title: "Bare".into(), ..Default::default() };
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(vec![bare]) });
    let d = Details {
        channel: Some("Found".into()),
        channel_url: Some("https://www.youtube.com/@found".into()),
        ..Default::default()
    };
    app.update(Msg::DetailsLoaded { id: "z9".into(), result: Ok(d) });
    assert_eq!(
        press(&mut app, "c"),
        vec![Effect::LoadFeed(Feed::Channel {
            name: "Found".into(),
            url: "https://www.youtube.com/@found".into(),
            query: None,
        })]
    );
}

// ---- polling ------------------------------------------------------------------

#[test]
fn a_player_is_not_polled_again_until_its_last_poll_answers() {
    let mut app = playing_a1();
    let polls = |fx: Vec<Effect>| fx.into_iter().filter(|e| *e == Effect::PollStatus(P1)).count();
    assert_eq!(polls(tick(&mut app, 5)), 1);
    assert_eq!(polls(tick(&mut app, 20)), 0, "slow player: no pile-up");
    app.update(Msg::PlayerStatus { player: P1, result: Ok(Status::default()) });
    assert_eq!(polls(tick(&mut app, 5)), 1);
}

#[test]
fn queue_additions_waiting_on_a_stream_are_listed_until_they_reach_the_player() {
    let mut app = playing_a1();
    press(&mut app, "ja");
    assert_eq!(app.waiting_for_queue(), vec!["Rainy jazz cafe".to_string()]);
    resolve_ok(&mut app, "b2");
    assert_eq!(app.waiting_for_queue(), Vec::<String>::new());
}

// ---- Look: Theme, Layout, Log ----------------------------------------------

use kinetube::app::{LogKind, LOG_LINES};
use kinetube::look::{Layout, Look, Theme};

#[test]
fn t_switches_to_the_next_theme_and_saves_the_look() {
    let mut app = home_loaded();
    let fx = press(&mut app, "T");
    let look = Look { theme: Theme::Phosphor, layout: Layout::Classic };
    assert_eq!(app.look(), look);
    assert_eq!(fx, vec![Effect::SaveLook(look)]);
    assert_eq!(app.message(), Some("Theme: Phosphor"));
}

#[test]
fn l_switches_to_the_next_layout_and_saves_the_look() {
    let mut app = home_loaded();
    let fx = press(&mut app, "L");
    let look = Look { theme: Theme::Classic, layout: Layout::LogStrip };
    assert_eq!(app.look(), look);
    assert_eq!(fx, vec![Effect::SaveLook(look)]);
    assert_eq!(app.message(), Some("Layout: Log strip"));
}

#[test]
fn t_and_l_are_typed_while_filtering() {
    let mut app = home_loaded();
    let fx = press(&mut app, "/TL");
    assert_eq!(app.input(), "TL");
    assert_eq!(app.look(), Look::default());
    assert!(fx.iter().all(|e| !matches!(e, Effect::SaveLook(_))));
}

#[test]
fn the_app_starts_with_the_saved_look() {
    let look = Look { theme: Theme::Amber, layout: Layout::TopBand };
    let (app, fx) = App::with_look(look);
    assert_eq!(app.look(), look);
    assert_eq!(fx, vec![Effect::LoadFeed(Feed::Home)]);
}

fn ticker_loaded() -> (App, Vec<Effect>) {
    let (mut app, _) = App::with_look(Look { theme: Theme::Classic, layout: Layout::Ticker });
    let fx = app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(three()) });
    (app, fx)
}

#[test]
fn the_ticker_layout_fetches_no_thumbnails() {
    let (mut app, mut fx) = ticker_loaded();
    fx.extend(press(&mut app, "jj"));
    assert!(fx.iter().all(|e| !matches!(e, Effect::FetchThumbnail(_))), "{fx:?}");
}

#[test]
fn leaving_the_ticker_layout_fetches_the_selected_thumbnail() {
    let (mut app, _) = ticker_loaded();
    press(&mut app, "j");
    let fx = press(&mut app, "L");
    assert!(fx.contains(&Effect::FetchThumbnail("b2".into())), "{fx:?}");
}

#[test]
fn log_lines_are_stamped_with_the_tick_they_arrived_on() {
    let (mut app, _) = App::new();
    for _ in 0..25 {
        app.update(Msg::Tick);
    }
    app.update(Msg::Log { text: "feed Home: 40 videos in 4.3s".into(), kind: LogKind::Ok });
    let line = app.log().last().unwrap();
    assert_eq!(line.ticks, 25);
    assert_eq!(line.text, "feed Home: 40 videos in 4.3s");
    assert_eq!(line.kind, LogKind::Ok);
}

#[test]
fn the_log_keeps_only_the_newest_lines() {
    let (mut app, _) = App::new();
    for i in 0..LOG_LINES + 5 {
        app.update(Msg::Log { text: format!("line {i}"), kind: LogKind::Info });
    }
    assert_eq!(app.log().len(), LOG_LINES);
    assert_eq!(app.log().first().unwrap().text, "line 5");
}
