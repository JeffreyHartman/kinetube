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

use kinetube::app::{DetailsState, PlayerId, Saved};
use kinetube::domain::{Details, Mode, Play, Quality, QueueEntry, Resolved, SavedQueue, Tv, WatchStream};
use kinetube::player::Status;

const P1: PlayerId = PlayerId(1);
const P2: PlayerId = PlayerId(2);

fn resolved(id: &str) -> Resolved {
    Resolved {
        details: Details { description: format!("about {id}"), ..Default::default() },
        // 1080p is the Stream `stream(id, Watch)` names; 720p is `watch720`.
        watch: vec![
            WatchStream { height: 1080, url: format!("https://stream.test/{id}/watch") },
            WatchStream { height: 720, url: format!("https://stream.test/{id}/watch720") },
        ],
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
    Effect::StartPlayer { player, play: Play { stream: format!("https://stream.test/{id}/{kind}"), title: title.into(), mode, start: None } }
}

fn stream(id: &str, mode: Mode) -> String {
    let kind = if mode == Mode::Watch { "watch" } else { "listen" };
    format!("https://stream.test/{id}/{kind}")
}

fn load(player: PlayerId, id: &str, title: &str, mode: Mode) -> Effect {
    Effect::Load { player, play: Play { stream: stream(id, mode), title: title.into(), mode, start: None } }
}

/// A Load that starts `seconds` into the Video.
fn load_at(player: PlayerId, id: &str, title: &str, mode: Mode, seconds: f64) -> Effect {
    Effect::Load { player, play: Play { stream: stream(id, mode), title: title.into(), mode, start: Some(seconds) } }
}

/// The Player reports Now Playing: this Video's Stream at `position`.
fn at(app: &mut App, player: PlayerId, id: &str, mode: Mode, position: f64) -> Vec<Effect> {
    now_playing(app, player, id, mode, position, None)
}

/// The Player reports Now Playing: this Video's Stream at `position`, out of
/// a length of `length` seconds.
fn at_of(app: &mut App, player: PlayerId, id: &str, mode: Mode, position: f64, length: f64) -> Vec<Effect> {
    now_playing(app, player, id, mode, position, Some(length))
}

fn now_playing(app: &mut App, player: PlayerId, id: &str, mode: Mode, position: f64, length: Option<f64>) -> Vec<Effect> {
    app.update(Msg::PlayerStatus {
        player,
        result: Ok(Status { stream: Some(stream(id, mode)), position: Some(position), duration: length, ..Default::default() }),
    })
}

/// The Player reports that the Video with this Stream reached its end.
fn ended(app: &mut App, player: PlayerId, id: &str, mode: Mode) -> Vec<Effect> {
    app.update(Msg::PlayerStatus {
        player,
        result: Ok(Status { stream: Some(stream(id, mode)), ended: true, paused: true, ..Default::default() }),
    })
}

/// `fx` without the Queue saves, for tests about what plays.
fn no_saves(fx: Vec<Effect>) -> Vec<Effect> {
    fx.into_iter().filter(|e| !matches!(e, Effect::SaveQueue(..))).collect()
}

fn queue_ids(app: &App) -> Vec<String> {
    app.queue().iter().map(|e| e.video.id.clone()).collect()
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
        no_saves(resolve_ok(&mut app, "a1")),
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
        no_saves(key(&mut app, Key::Enter)),
        vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]
    );
}

#[test]
fn enter_before_the_stream_is_known_plays_when_it_arrives() {
    let mut app = home_loaded();
    assert_eq!(key(&mut app, Key::Enter), vec![Effect::Resolve("a1".into())]);
    assert_eq!(
        no_saves(resolve_ok(&mut app, "a1")),
        vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]
    );
}

/// The Prefetch runs at nice 10, so a play races a normal-priority lookup
/// against it (ADR 0006).
#[test]
fn enter_during_a_prefetch_races_a_lookup_against_it() {
    let mut app = home_loaded();
    tick(&mut app, PREFETCH_REST);
    assert_eq!(key(&mut app, Key::Enter), vec![Effect::Resolve("a1".into())]);
}

#[test]
fn a_second_play_during_a_raced_prefetch_asks_nothing_more() {
    let mut app = home_loaded();
    tick(&mut app, PREFETCH_REST);
    key(&mut app, Key::Enter);
    assert_eq!(key(&mut app, Key::Enter), vec![], "the play lookup already runs");
    assert_eq!(press(&mut app, "P"), vec![]);
}

#[test]
fn a_play_waiting_on_a_play_lookup_asks_nothing_more() {
    let mut app = home_loaded();
    assert_eq!(key(&mut app, Key::Enter), vec![Effect::Resolve("a1".into())]);
    assert_eq!(key(&mut app, Key::Enter), vec![]);
}

#[test]
fn the_one_answer_to_a_raced_prefetch_plays_the_waiting_video_once() {
    let mut app = home_loaded();
    tick(&mut app, PREFETCH_REST);
    key(&mut app, Key::Enter);
    assert_eq!(
        no_saves(resolve_ok(&mut app, "a1")),
        vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]
    );
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    assert_eq!(resolves(tick(&mut app, 1)), vec![], "nothing is left to look up");
}

#[test]
fn with_a_player_open_enter_replaces_what_it_plays() {
    let mut app = playing_a1();
    press(&mut app, "j");
    resolve_ok(&mut app, "b2");
    assert_eq!(
        no_saves(key(&mut app, Key::Enter)),
        vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]
    );
}

#[test]
fn adding_to_the_queue_with_no_player_starts_one() {
    let mut app = home_loaded();
    resolve_ok(&mut app, "a1");
    assert_eq!(no_saves(press(&mut app, "a")), vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]);
}

#[test]
fn capital_p_opens_another_player_which_becomes_active() {
    let mut app = playing_a1();
    press(&mut app, "j");
    resolve_ok(&mut app, "b2");
    assert_eq!(
        no_saves(press(&mut app, "P")),
        vec![Effect::Stop(P1), start(P2, "b2", "Rainy jazz cafe", Mode::Watch)],
        "a1 is a Queue entry, and the Queue plays in one place only"
    );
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
    assert_eq!(no_saves(resolve_ok(&mut app, "b2")), vec![start(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["b2"], "a1 never played, so it is not in the Queue");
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
        result: Ok(Resolved { watch: vec![], ..resolved("a1") }),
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
    assert_eq!(
        app.update(Msg::PlayerStatus { player: P2, result: Err("closed".into()) }),
        vec![Effect::ForgetPlayer(P2)],
        "the runtime lets go of the closed Player's task"
    );
    assert_eq!(app.active_player(), Some(P1));
    app.update(Msg::PlayerStatus { player: P1, result: Err("closed".into()) });
    assert_eq!(app.active_player(), None);
    assert_eq!(app.now_playing(), None);
    resolve_ok(&mut app, "c3");
    press(&mut app, "j");
    assert!(matches!(no_saves(key(&mut app, Key::Enter))[..], [Effect::StartPlayer { player: PlayerId(3), .. }]));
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

// ---- the Queue, held by kinetube (ADR 0005) -----------------------------------

/// Home loaded, every Video resolved, nothing playing.
fn all_resolved() -> App {
    let mut app = home_loaded();
    for id in ["a1", "b2", "c3"] {
        resolve_ok(&mut app, id);
    }
    app
}

/// a1 played with Enter into an empty Queue, then b2 and c3 added: the Queue
/// a1 (playing), b2, c3.
fn queue_b2_c3_while_a1_plays() -> App {
    let mut app = all_resolved();
    key(&mut app, Key::Enter);
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "jaja");
    app
}

#[test]
fn a_adds_to_the_queue_and_leaves_the_playing_video_alone() {
    let mut app = playing_a1();
    press(&mut app, "j");
    assert_eq!(no_saves(press(&mut app, "a")), vec![], "no lookup until its turn comes");
    assert_eq!(queue_ids(&app), vec!["a1", "b2"]);
    assert_eq!(app.queue()[1].mode, Mode::Watch);
}

#[test]
fn capital_a_adds_to_the_queue_in_listen() {
    let mut app = playing_a1();
    press(&mut app, "jA");
    assert_eq!(queue_ids(&app), vec!["a1", "b2"]);
    assert_eq!(app.queue()[1].mode, Mode::Listen);
}

#[test]
fn a_starts_the_queue_when_nothing_plays() {
    let mut app = all_resolved();
    assert_eq!(no_saves(press(&mut app, "a")), vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["a1"]);
    assert_eq!(app.queue_playing_row(), Some(0));
    press(&mut app, "j");
    assert_eq!(no_saves(press(&mut app, "a")), vec![], "the Queue already plays");
}

#[test]
fn capital_a_starts_the_queue_in_listen_when_nothing_plays() {
    let mut app = all_resolved();
    assert_eq!(no_saves(press(&mut app, "A")), vec![start(P1, "a1", "Lofi beats to study to", Mode::Listen)]);
}

#[test]
fn starting_the_queue_waits_on_its_stream_and_shows_it_as_waiting() {
    let mut app = home_loaded();
    assert_eq!(no_saves(press(&mut app, "a")), vec![Effect::Resolve("a1".into())]);
    assert_eq!(app.queue_finding_stream(), Some(0));
    assert_eq!(app.waiting(), 1);
    press(&mut app, "j");
    assert_eq!(no_saves(press(&mut app, "a")), vec![], "b2 waits for its turn");
    assert_eq!(
        resolve_ok(&mut app, "a1"),
        vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]
    );
    assert_eq!(app.queue_finding_stream(), None);
    assert_eq!(app.waiting(), 0);
}

// ---- Enter puts the Video in the Queue (ADR 0007) ---------------------------

#[test]
fn enter_with_an_empty_queue_plays_the_video_as_its_only_entry() {
    let mut app = all_resolved();
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![start(P1, "a1", "Lofi beats to study to", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["a1"]);
    assert_eq!(app.queue_playing_row(), Some(0));
}

#[test]
fn enter_on_a_new_video_puts_it_at_the_current_entry_which_moves_down_with_its_resume_position() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "5j");
    key(&mut app, Key::Enter); // the Queue plays b2, its second row
    at(&mut app, P1, "b2", Mode::Watch, 61.5);
    press(&mut app, "1j");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![load(P1, "c3", "Synthwave for coding", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["a1", "c3", "b2"]);
    assert_eq!(app.queue()[2].resume, Some(61.5), "b2 keeps where it stopped");
    assert_eq!(app.queue_playing_row(), Some(1));
}

#[test]
fn enter_on_a_feed_video_in_the_queue_plays_that_entry_where_it_stands() {
    let mut app = saved_queue_a1_half_watched_b2(None);
    press(&mut app, "jj");
    key(&mut app, Key::Enter); // c3 goes in at the Current entry: c3, a1, b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "kk");
    assert_eq!(
        no_saves(key(&mut app, Key::Enter)),
        vec![load_at(P1, "a1", "Lofi beats to study to", Mode::Watch, 40.0)],
        "a1 starts at its Resume position"
    );
    assert_eq!(queue_ids(&app), vec!["c3", "a1", "b2"], "no second copy, and no row moves");
    assert_eq!(app.queue_playing_row(), Some(1));
}

#[test]
fn enter_while_the_queue_plays_continues_the_queue_after_the_new_video() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "j");
    key(&mut app, Key::Enter); // c3 goes in at a1's row
    assert_eq!(queue_ids(&app), vec!["c3", "a1", "b2"]);
    assert_eq!(
        no_saves(ended(&mut app, P1, "c3", Mode::Watch)),
        vec![load(P1, "a1", "Lofi beats to study to", Mode::Watch)],
        "a1 did not end, so it plays again after c3"
    );
    assert_eq!(queue_ids(&app), vec!["a1", "b2"]);
}

/// Enter played a1 with the Queue stopped, and b2 and c3 were added while
/// it played.
#[test]
fn enter_with_the_queue_stopped_then_a_continues_the_queue() {
    let mut app = queue_b2_c3_while_a1_plays();
    assert_eq!(no_saves(ended(&mut app, P1, "a1", Mode::Watch)), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["b2", "c3"]);
    assert_eq!(app.queue_playing_row(), Some(0));
}

#[test]
fn n_during_an_enter_video_plays_the_videos_added_during_it() {
    let mut app = queue_b2_c3_while_a1_plays();
    assert_eq!(no_saves(press(&mut app, "n")), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
}

/// The Queue b2, c3 saved by an earlier run, and a1 played with Enter.
fn a1_played_with_a_saved_queue() -> App {
    let queue = vec![
        QueueEntry { video: video("b2", "Rainy jazz cafe", "Cafe Music"), mode: Mode::Watch, resume: None },
        QueueEntry { video: video("c3", "Synthwave for coding", "Neon"), mode: Mode::Watch, resume: None },
    ];
    let (mut app, _) = App::with_saved(Saved { queue: SavedQueue { entries: queue, current: 0 }, ..Default::default() });
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(three()) });
    resolve_ok(&mut app, "a1");
    key(&mut app, Key::Enter);
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    app
}

#[test]
fn after_an_enter_video_the_player_stops_if_the_queue_was_not_playing() {
    let mut app = a1_played_with_a_saved_queue();
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"], "a1 went in at the Current entry");
    assert_eq!(no_saves(ended(&mut app, P1, "a1", Mode::Watch)), vec![]);
    assert_eq!(queue_ids(&app), vec!["b2", "c3"]);
    assert_eq!(app.queue_playing_row(), None);
}

#[test]
fn enter_with_the_queue_stopped_plays_the_video_then_stops_with_the_next_row_current() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "5j");
    key(&mut app, Key::Enter); // the Queue plays b2
    app.update(Msg::PlayerStatus { player: P1, result: Err("player closed".into()) });
    assert_eq!(app.current_entry(), Some(1), "the Queue stopped at b2");
    press(&mut app, "1j");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![start(P2, "c3", "Synthwave for coding", Mode::Watch)]);
    app.update(Msg::PlayerStarted { player: P2, result: Ok(()) });
    assert_eq!(queue_ids(&app), vec!["a1", "c3", "b2"]);
    assert_eq!(no_saves(ended(&mut app, P2, "c3", Mode::Watch)), vec![], "the Player stops");
    assert_eq!(queue_ids(&app), vec!["a1", "b2"]);
    assert_eq!(app.current_entry(), Some(1), "b2 plays when the Queue starts again");
    assert_eq!(app.queue_playing_row(), None);
}

#[test]
fn n_during_an_enter_video_stops_the_player_if_the_queue_was_not_playing() {
    let mut app = a1_played_with_a_saved_queue();
    assert_eq!(no_saves(press(&mut app, "n")), vec![Effect::Stop(P1)]);
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"], "the skipped a1 stays");
    assert_eq!(app.current_entry(), Some(1), "b2 plays when the Queue starts again");
    assert_eq!(press(&mut app, "n"), vec![], "nothing plays any more");
}

/// The Queue a1 (stopped 40 s in), b2, saved by an earlier run, with
/// every Video resolved.
fn saved_queue_a1_half_watched_b2(tv: Option<Tv>) -> App {
    let queue = vec![
        QueueEntry { video: video("a1", "Lofi beats to study to", "Lofi Girl"), mode: Mode::Watch, resume: Some(40.0) },
        QueueEntry { video: video("b2", "Rainy jazz cafe", "Cafe Music"), mode: Mode::Watch, resume: None },
    ];
    let (mut app, _) = App::with_saved(Saved { queue: SavedQueue { entries: queue, current: 0 }, tv, ..Default::default() });
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(three()) });
    for id in ["a1", "b2", "c3"] {
        resolve_ok(&mut app, id);
    }
    app
}

#[test]
fn enter_on_a_queued_video_plays_its_queue_entry_from_its_resume_position() {
    let mut app = saved_queue_a1_half_watched_b2(None);
    let fx = key(&mut app, Key::Enter);
    assert_eq!(fx, vec![Effect::StartPlayer { player: P1, play: Play { stream: stream("a1", Mode::Watch), title: "Lofi beats to study to".into(), mode: Mode::Watch, start: Some(40.0) } }]);
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    assert_eq!(app.queue_playing_row(), Some(0));
    assert_eq!(no_saves(ended(&mut app, P1, "a1", Mode::Watch)), vec![], "the Queue was stopped, so it stops again");
    assert_eq!(queue_ids(&app), vec!["b2"], "a1 played to its end and left the Queue");
    assert_eq!(app.current_entry(), Some(0));
}

#[test]
fn enter_on_a_queued_video_then_a_continues_the_queue() {
    let mut app = saved_queue_a1_half_watched_b2(None);
    key(&mut app, Key::Enter);
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "jja"); // c3
    assert_eq!(no_saves(ended(&mut app, P1, "a1", Mode::Watch)), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
}

#[test]
fn each_queue_row_knows_how_much_of_its_video_was_played() {
    let mut app = saved_queue_a1_half_watched_b2(None);
    assert_eq!(app.queue_played(0), Some(40.0), "its Resume position");
    assert_eq!(app.queue_played(1), None, "never started");
    press(&mut app, "5");
    key(&mut app, Key::Enter);
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    assert_eq!(app.queue_played(0), Some(40.0), "no poll yet: where it was sent to start");
    at(&mut app, P1, "a1", Mode::Watch, 72.5);
    assert_eq!(app.queue_played(0), Some(72.5), "the playing row follows Now Playing");
}

#[test]
fn t_on_a_queued_video_plays_its_queue_entry_on_the_tv() {
    let mut app = saved_queue_a1_half_watched_b2(Some(living_room()));
    let fx = press(&mut app, "t");
    assert_eq!(fx, vec![Effect::StartTvPlayer { player: P1, tv: living_room(), play: Play { stream: stream("a1", Mode::Watch), title: "Lofi beats to study to".into(), mode: Mode::Watch, start: Some(40.0) } }]);
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    assert_eq!(no_saves(press(&mut app, "n")), vec![Effect::Stop(P1)], "the Queue was stopped, so it stops again");
    assert_eq!(queue_ids(&app), vec!["a1", "b2"]);
    assert_eq!(app.current_entry(), Some(1));
}

#[test]
fn n_during_an_enter_video_continues_the_queue_if_it_was_playing() {
    let mut app = all_resolved();
    press(&mut app, "a");
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "j");
    key(&mut app, Key::Enter);
    assert_eq!(no_saves(press(&mut app, "n")), vec![load(P1, "a1", "Lofi beats to study to", Mode::Watch)]);
}

#[test]
fn a_queue_video_leaves_the_queue_when_it_ends_and_the_next_one_plays() {
    let mut app = home_loaded();
    resolve_ok(&mut app, "a1");
    press(&mut app, "aja"); // a1 plays, b2 waits for its turn
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    assert_eq!(no_saves(ended(&mut app, P1, "a1", Mode::Watch)), vec![Effect::Resolve("b2".into())]);
    assert_eq!(queue_ids(&app), vec!["b2"]);
    assert_eq!(app.queue_finding_stream(), Some(0));
    assert_eq!(resolve_ok(&mut app, "b2"), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    assert_eq!(app.queue_playing_row(), Some(0));
    assert_eq!(no_saves(ended(&mut app, P1, "b2", Mode::Watch)), vec![], "the Queue is empty: the Player stops");
    assert_eq!(queue_ids(&app), Vec::<String>::new());
}

#[test]
fn the_end_is_reported_once_per_video() {
    let mut app = all_resolved();
    press(&mut app, "ajaja");
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    assert_eq!(no_saves(ended(&mut app, P1, "a1", Mode::Watch)).len(), 1);
    assert_eq!(
        ended(&mut app, P1, "a1", Mode::Watch),
        vec![],
        "a late poll of the Video that already ended moves nothing"
    );
    assert_eq!(queue_ids(&app), vec!["b2", "c3"]);
}

#[test]
fn n_keeps_the_skipped_entry_with_its_resume_position_and_plays_the_next_row() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 61.5);
    assert_eq!(no_saves(press(&mut app, "n")), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["a1", "b2"], "a1 stays in its row");
    assert_eq!(app.queue()[0].resume, Some(61.5));
    assert_eq!(app.current_entry(), Some(1));
    assert_eq!(app.queue_playing_row(), Some(1));
}

/// a1 skipped at 61.5 s; the Queue: a1, b2 (playing).
fn a1_skipped_at_61_5() -> App {
    let mut app = all_resolved();
    press(&mut app, "aja");
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 61.5);
    press(&mut app, "n");
    app
}

#[test]
fn enter_on_a_skipped_entry_plays_it_from_its_resume_position() {
    let mut app = a1_skipped_at_61_5();
    press(&mut app, "5kk");
    assert_eq!(
        no_saves(key(&mut app, Key::Enter)),
        vec![load_at(P1, "a1", "Lofi beats to study to", Mode::Watch, 61.5)]
    );
    assert_eq!(app.queue_playing_row(), Some(0));
}

#[test]
fn after_a_skip_a_video_that_ends_still_leaves_the_queue() {
    let mut app = a1_skipped_at_61_5();
    assert_eq!(no_saves(ended(&mut app, P1, "b2", Mode::Watch)), vec![], "b2 was the last row: the Player stops");
    assert_eq!(queue_ids(&app), vec!["a1"], "b2 ended and left; the skipped a1 stays");
    assert_eq!(app.queue()[0].resume, Some(61.5));
}

#[test]
fn the_next_queue_video_gets_a_fresh_stream() {
    let mut app = all_resolved();
    press(&mut app, "aja");
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    app.update(Msg::PlayerStatus { player: P1, result: Ok(Status::default()) });
    tick(&mut app, 4 * 60 * 60 * 10 + 1); // b2's Stream is now too old
    let fx = ended(&mut app, P1, "a1", Mode::Watch);
    assert_eq!(resolves(fx), vec![Effect::Resolve("b2".into())]);
    assert_eq!(resolve_ok(&mut app, "b2"), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
}

#[test]
fn the_queue_tab_shows_the_queue_with_no_player_open() {
    let mut app = home_loaded();
    press(&mut app, "jajA"); // b2 waits on its lookup, c3 waits its turn
    press(&mut app, "5");
    assert_eq!(app.active_player(), None);
    assert_eq!(queue_ids(&app), vec!["b2", "c3"]);
    assert_eq!(app.queue_finding_stream(), Some(0));
}

#[test]
fn enter_on_a_queue_row_starts_the_queue_at_that_row() {
    let mut app = queue_b2_c3_while_a1_plays();
    press(&mut app, "5jj");
    assert_eq!(app.cursor(), 2);
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![load(P1, "c3", "Synthwave for coding", Mode::Watch)]);
    assert_eq!(app.queue_playing_row(), Some(2));
    assert_eq!(
        no_saves(ended(&mut app, P1, "c3", Mode::Watch)),
        vec![],
        "after the last row the Queue stops; it does not wrap to the top"
    );
    assert_eq!(queue_ids(&app), vec!["a1", "b2"]);
    assert_eq!(app.queue_playing_row(), None);
}

#[test]
fn n_on_the_last_queue_row_stops_the_player_and_keeps_every_entry() {
    let mut app = queue_b2_c3_while_a1_plays();
    press(&mut app, "5jj");
    key(&mut app, Key::Enter); // the Queue plays c3, its last row
    assert_eq!(no_saves(press(&mut app, "n")), vec![Effect::Stop(P1)]);
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"]);
    assert_eq!(app.queue_playing_row(), None);
    assert_eq!(app.current_entry(), None, "the Queue ran past its last row");
}

#[test]
fn d_removes_a_queue_row() {
    let mut app = queue_b2_c3_while_a1_plays();
    press(&mut app, "5j");
    assert_eq!(no_saves(press(&mut app, "d")), vec![]);
    assert_eq!(queue_ids(&app), vec!["a1", "c3"]);
    press(&mut app, "d");
    assert_eq!(queue_ids(&app), vec!["a1"]);
    press(&mut app, "d");
    assert_eq!(queue_ids(&app), Vec::<String>::new());
    assert_eq!(press(&mut app, "d"), vec![]);
}

#[test]
fn d_on_the_playing_row_lets_the_video_finish_then_the_queue_goes_on() {
    let mut app = all_resolved();
    press(&mut app, "ajaja"); // a1 plays; b2, c3
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "5");
    assert_eq!(no_saves(press(&mut app, "d")), vec![], "a1 keeps playing");
    assert_eq!(queue_ids(&app), vec!["b2", "c3"]);
    assert_eq!(app.queue_playing_row(), None);
    assert_eq!(ended(&mut app, P1, "a1", Mode::Watch), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["b2", "c3"]);
}

#[test]
fn d_on_a_row_still_finding_its_stream_plays_the_next_entry() {
    let mut app = home_loaded();
    resolve_ok(&mut app, "b2");
    press(&mut app, "a"); // the Queue waits on a1's lookup
    press(&mut app, "ja"); // b2, already resolved
    press(&mut app, "5");
    assert_eq!(app.queue_finding_stream(), Some(0));
    assert_eq!(no_saves(press(&mut app, "d")), vec![start(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["b2"]);
    assert_eq!(app.queue_playing_row(), Some(0));
    assert_eq!(resolve_ok(&mut app, "a1"), vec![], "a1's late lookup plays nothing");
}

#[test]
fn closing_the_player_keeps_the_queue_and_the_next_start_plays_the_current_entry() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // a1 plays, b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    app.update(Msg::PlayerStatus { player: P1, result: Err("player closed".into()) });
    assert_eq!(app.active_player(), None);
    assert_eq!(queue_ids(&app), vec!["a1", "b2"], "a1 did not end");
    assert_eq!(app.queue_playing_row(), None);
    press(&mut app, "j");
    assert_eq!(
        no_saves(press(&mut app, "a")),
        vec![start(P2, "a1", "Lofi beats to study to", Mode::Watch)],
        "nothing plays, so a starts the Queue at its Current entry, a1, in a new Player"
    );
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"]);
}

#[test]
fn a_failed_lookup_for_the_queue_stops_it_and_says_why() {
    let mut app = home_loaded();
    press(&mut app, "a");
    let fx = app.update(Msg::Resolved { id: "a1".into(), result: Err("Video unavailable".into()) });
    assert_eq!(fx, vec![]);
    assert!(app.message().unwrap().contains("Video unavailable"));
    assert_eq!(queue_ids(&app), vec!["a1"]);
    assert_eq!(app.queue_finding_stream(), None);
}

#[test]
fn capital_p_during_the_queue_stops_its_video_and_the_queue_resumes_after() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing on Player 1), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 61.5);
    press(&mut app, "j");
    assert_eq!(
        no_saves(press(&mut app, "P")),
        vec![Effect::Stop(P1), start(P2, "c3", "Synthwave for coding", Mode::Watch)],
        "the Queue Video does not play on, unseen, in the old Player"
    );
    assert_eq!(queue_ids(&app), vec!["c3", "a1", "b2"]);
    assert_eq!(app.queue()[1].resume, Some(61.5));
    app.update(Msg::PlayerStarted { player: P2, result: Ok(()) });
    assert_eq!(
        no_saves(ended(&mut app, P2, "c3", Mode::Watch)),
        vec![load_at(P2, "a1", "Lofi beats to study to", Mode::Watch, 61.5)],
        "the Queue continues on the Active Player, where a1 stopped"
    );
    assert_eq!(no_saves(ended(&mut app, P2, "a1", Mode::Watch)), vec![load(P2, "b2", "Rainy jazz cafe", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["b2"], "a1 played once");
}

#[test]
fn a_queue_video_interrupted_by_enter_resumes_where_it_stopped() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 61.5);
    press(&mut app, "j");
    key(&mut app, Key::Enter); // c3 goes in at a1's row, and a1 moves down
    at(&mut app, P1, "c3", Mode::Watch, 5.0);
    press(&mut app, "5j");
    assert_eq!(
        no_saves(key(&mut app, Key::Enter)),
        vec![load_at(P1, "a1", "Lofi beats to study to", Mode::Watch, 61.5)]
    );
}

#[test]
fn a_queue_video_whose_player_closed_resumes_where_it_stopped() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 61.5);
    app.update(Msg::PlayerStatus { player: P1, result: Err("player closed".into()) });
    press(&mut app, "5");
    assert_eq!(
        key(&mut app, Key::Enter),
        vec![Effect::StartPlayer { player: P2, play: Play { stream: stream("a1", Mode::Watch), title: "Lofi beats to study to".into(), mode: Mode::Watch, start: Some(61.5) } }]
    );
}

#[test]
fn starting_the_queue_at_another_row_keeps_the_stopped_videos_position() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 61.5);
    press(&mut app, "5j");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    press(&mut app, "k");
    assert_eq!(
        no_saves(key(&mut app, Key::Enter)),
        vec![load_at(P1, "a1", "Lofi beats to study to", Mode::Watch, 61.5)]
    );
}

#[test]
fn a_video_that_ended_leaves_no_position_behind() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 61.5);
    ended(&mut app, P1, "a1", Mode::Watch); // b2 plays
    press(&mut app, "ka"); // the Queue: b2 (playing), a1
    assert_eq!(
        no_saves(press(&mut app, "n")),
        vec![load(P1, "a1", "Lofi beats to study to", Mode::Watch)],
        "a1 added again starts from the beginning"
    );
}

// ---- a stop in the last 30 seconds counts as the end (ADR 0007) -------------

#[test]
fn n_in_the_last_30_seconds_removes_the_entry() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at_of(&mut app, P1, "a1", Mode::Watch, 580.0, 600.0);
    assert_eq!(no_saves(press(&mut app, "n")), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["b2"], "a1 counts as ended");
    assert_eq!(app.queue_playing_row(), Some(0));
}

#[test]
fn n_five_minutes_before_the_end_keeps_the_entry_with_its_resume_position() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at_of(&mut app, P1, "a1", Mode::Watch, 300.0, 600.0);
    press(&mut app, "n");
    assert_eq!(queue_ids(&app), vec!["a1", "b2"]);
    assert_eq!(app.queue()[0].resume, Some(300.0));
    assert_eq!(app.queue_playing_row(), Some(1));
}

#[test]
fn enter_on_another_video_in_the_last_30_seconds_removes_the_interrupted_entry() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at_of(&mut app, P1, "a1", Mode::Watch, 580.0, 600.0);
    press(&mut app, "j");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![load(P1, "c3", "Synthwave for coding", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["c3", "b2"], "a1 counts as ended, and c3 takes its row");
    assert_eq!(app.current_entry(), Some(0));
    assert_eq!(app.queue_playing_row(), Some(0));
}

#[test]
fn enter_on_another_queue_row_in_the_last_30_seconds_removes_the_interrupted_entry() {
    let mut app = queue_b2_c3_while_a1_plays();
    at_of(&mut app, P1, "a1", Mode::Watch, 580.0, 600.0);
    press(&mut app, "5j");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["b2", "c3"], "a1 counts as ended");
    assert_eq!(app.queue_playing_row(), Some(0));
}

#[test]
fn enter_on_the_playing_queue_row_in_its_last_30_seconds_plays_it_again_from_the_start() {
    let mut app = queue_b2_c3_while_a1_plays();
    at_of(&mut app, P1, "a1", Mode::Watch, 580.0, 600.0);
    press(&mut app, "5");
    assert_eq!(app.cursor(), 0, "setup: the cursor is on a1, the row that plays");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![load(P1, "a1", "Lofi beats to study to", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"], "Enter on the row that plays is no interruption");
    assert_eq!(app.queue()[0].resume, None);
    assert_eq!(app.queue_playing_row(), Some(0));
    assert_eq!(no_saves(ended(&mut app, P1, "a1", Mode::Watch)), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
}

#[test]
fn enter_on_the_playing_feed_video_in_its_last_30_seconds_plays_it_again_from_the_start() {
    let mut app = queue_b2_c3_while_a1_plays();
    at_of(&mut app, P1, "a1", Mode::Watch, 580.0, 600.0);
    press(&mut app, "g");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![load(P1, "a1", "Lofi beats to study to", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"]);
    assert_eq!(app.queue()[0].resume, None);
    assert_eq!(app.queue_playing_row(), Some(0));
    assert_eq!(no_saves(ended(&mut app, P1, "a1", Mode::Watch)), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
}

#[test]
fn enter_on_a_video_with_no_playable_stream_leaves_the_playing_entry_alone() {
    let mut app = queue_b2_c3_while_a1_plays();
    app.update(Msg::Resolved { id: "c3".into(), result: Ok(Resolved { watch: vec![], ..resolved("c3") }) });
    at_of(&mut app, P1, "a1", Mode::Watch, 580.0, 600.0);
    assert_eq!(selected_id(&app).as_deref(), Some("c3"), "setup");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![], "a1 plays on");
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"], "a1 was not interrupted, so it stays");
    assert_eq!(app.queue_playing_row(), Some(0));
}

#[test]
fn a_video_that_ends_while_the_next_rows_stream_is_looked_up_leaves_the_queue() {
    let mut app = home_loaded();
    resolve_ok(&mut app, "a1");
    press(&mut app, "aja"); // the Queue: a1 (playing), b2 with no Stream yet
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at_of(&mut app, P1, "a1", Mode::Watch, 100.0, 600.0);
    assert_eq!(no_saves(press(&mut app, "n")), vec![Effect::Resolve("b2".into())], "a1 plays on while b2 is looked up");
    assert_eq!(no_saves(ended(&mut app, P1, "a1", Mode::Watch)), vec![]);
    assert_eq!(queue_ids(&app), vec!["b2"], "a1 ended, so it left the Queue");
    assert_eq!(app.queue_finding_stream(), Some(0));
    assert_eq!(no_saves(resolve_ok(&mut app, "b2")), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
}

#[test]
fn n_after_d_and_a_on_the_playing_video_plays_the_current_entry() {
    let mut app = queue_b2_c3_while_a1_plays();
    press(&mut app, "5d"); // a1 plays on with no row; b2 is the Current entry
    press(&mut app, "1ga"); // a1 goes back in, at the bottom
    assert_eq!(queue_ids(&app), vec!["b2", "c3", "a1"]);
    assert_eq!(no_saves(press(&mut app, "n")), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    assert_eq!(app.current_entry(), Some(0));
}

#[test]
fn a_player_that_closes_in_the_last_30_seconds_removes_the_entry() {
    let mut app = queue_b2_c3_while_a1_plays();
    at_of(&mut app, P1, "a1", Mode::Watch, 580.0, 600.0);
    app.update(Msg::PlayerStatus { player: P1, result: Err("player closed".into()) });
    assert_eq!(queue_ids(&app), vec!["b2", "c3"], "a1 counts as ended");
    press(&mut app, "5");
    assert_eq!(app.current_entry(), Some(0), "b2 plays next");
}

#[test]
fn quitting_in_the_last_30_seconds_saves_a_queue_without_the_entry() {
    let mut app = queue_b2_c3_while_a1_plays();
    at_of(&mut app, P1, "a1", Mode::Watch, 580.0, 600.0);
    let fx = press(&mut app, "q");
    assert!(app.should_quit());
    assert_eq!(saves(&fx), vec![vec!["b2", "c3"]]);
}

#[test]
fn a_video_of_unknown_length_keeps_its_resume_position() {
    let (mut app, _) = App::new();
    let videos = three().into_iter().map(|v| Video { duration: None, ..v }).collect();
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(videos) });
    for id in ["a1", "b2"] {
        resolve_ok(&mut app, id);
    }
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 5000.0);
    press(&mut app, "n");
    assert_eq!(queue_ids(&app), vec!["a1", "b2"]);
    assert_eq!(app.queue()[0].resume, Some(5000.0));
}

#[test]
fn the_players_length_counts_before_the_feeds() {
    // The feed says 300 s; the Player knows the Video is 600 s long.
    let mut app = queue_b2_c3_while_a1_plays();
    at_of(&mut app, P1, "a1", Mode::Watch, 290.0, 600.0);
    press(&mut app, "n");
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"]);
    assert_eq!(app.queue()[0].resume, Some(290.0));
}

#[test]
fn without_a_length_from_the_player_the_feeds_length_counts() {
    // The feed says 300 s.
    let mut app = queue_b2_c3_while_a1_plays();
    at(&mut app, P1, "a1", Mode::Watch, 290.0);
    press(&mut app, "n");
    assert_eq!(queue_ids(&app), vec!["b2", "c3"]);
}

// ---- the saved Queue, and clearing it --------------------------------------

#[test]
fn quitting_saves_where_the_playing_queue_video_stopped() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 61.5);
    let fx = press(&mut app, "q");
    assert!(app.should_quit());
    let saved: Vec<_> = fx
        .iter()
        .filter_map(|e| match e {
            Effect::SaveQueue(q) => Some(q.entries.iter().map(|e| e.resume).collect::<Vec<_>>()),
            _ => None,
        })
        .collect();
    assert_eq!(saved, vec![vec![Some(61.5), None]], "a1 resumes at 61.5 s on the next run");
}

#[test]
fn ctrl_c_quits_and_saves_like_q() {
    let mut app = all_resolved();
    press(&mut app, "a");
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 61.5);
    press(&mut app, "/"); // q would be typed into the Filter
    let fx = app.update(Msg::Quit);
    assert!(app.should_quit());
    assert_eq!(saves(&fx), vec![vec!["a1".to_string()]]);
}


/// The Queue saves among `fx`, as the Video IDs each one saves.
fn saves(fx: &[Effect]) -> Vec<Vec<String>> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::SaveQueue(q) => Some(q.entries.iter().map(|e| e.video.id.clone()).collect()),
            _ => None,
        })
        .collect()
}

#[test]
fn every_queue_change_saves_the_queue() {
    let mut app = all_resolved();
    assert_eq!(saves(&press(&mut app, "a")), vec![vec!["a1"]], "add");
    assert_eq!(saves(&press(&mut app, "jA")), vec![vec!["a1", "b2"]], "add in Listen");
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    assert_eq!(saves(&ended(&mut app, P1, "a1", Mode::Watch)), vec![vec!["b2"]], "an ended Video leaves");
    press(&mut app, "ja");
    at(&mut app, P1, "b2", Mode::Listen, 30.0);
    assert_eq!(saves(&press(&mut app, "n")), vec![vec!["b2", "c3"]], "a skipped Video keeps its Resume position");
    assert_eq!(saves(&press(&mut app, "5kd")), vec![vec!["c3"]], "d");
}

#[test]
fn moving_the_cursor_without_a_queue_change_saves_nothing() {
    let mut app = queue_b2_c3_while_a1_plays();
    let mut fx = press(&mut app, "5jk");
    fx.extend(tick(&mut app, 50));
    fx.extend(press(&mut app, "1j"));
    assert_eq!(saves(&fx), Vec::<Vec<String>>::new());
}

#[test]
fn a_saved_queue_given_at_startup_is_on_the_queue_tab_and_does_not_play() {
    let queue = vec![
        QueueEntry { video: video("b2", "Rainy jazz cafe", "Cafe Music"), mode: Mode::Watch, resume: None },
        QueueEntry { video: video("c3", "Synthwave for coding", "Neon"), mode: Mode::Listen, resume: None },
    ];
    let (mut app, fx) = App::with_saved(Saved { queue: SavedQueue { entries: queue.clone(), current: 0 }, ..Default::default() });
    assert_eq!(fx, vec![Effect::LoadFeed(Feed::Home)], "nothing plays and nothing is saved");
    press(&mut app, "5");
    assert_eq!(app.queue(), &queue[..]);
    assert_eq!(app.queue_playing_row(), None);
    assert_eq!(key(&mut app, Key::Enter), vec![Effect::Resolve("b2".into())], "Enter starts it at a row");
}

#[test]
fn capital_c_then_y_clears_the_queue_and_saves_it() {
    let mut app = queue_b2_c3_while_a1_plays();
    press(&mut app, "5");
    assert_eq!(press(&mut app, "C"), vec![]);
    assert_eq!(app.input_mode(), InputMode::ClearQueue);
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"], "nothing changes until y");
    assert_eq!(saves(&press(&mut app, "y")), vec![Vec::<String>::new()]);
    assert_eq!(queue_ids(&app), Vec::<String>::new());
    assert_eq!(app.input_mode(), InputMode::Normal);
}

#[test]
fn capital_c_then_any_other_key_leaves_the_queue_alone() {
    for k in [Key::Char('n'), Key::Char('d'), Key::Esc, Key::Enter] {
        let mut app = queue_b2_c3_while_a1_plays();
        press(&mut app, "5C");
        assert_eq!(key(&mut app, k), vec![], "{k:?} does nothing but close the question");
        assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"]);
        assert_eq!(app.input_mode(), InputMode::Normal);
    }
}

#[test]
fn capital_c_asks_only_on_the_queue_tab() {
    let mut app = queue_b2_c3_while_a1_plays();
    press(&mut app, "C");
    assert_eq!(app.input_mode(), InputMode::Normal);
    press(&mut app, "y");
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"]);
}

#[test]
fn clearing_the_playing_queue_lets_its_video_finish_then_stops() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // a1 plays from the Queue; b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    assert_eq!(press(&mut app, "5Cy"), vec![Effect::SaveQueue(SavedQueue::default())], "a1 plays on");
    assert_eq!(ended(&mut app, P1, "a1", Mode::Watch), vec![]);
    let fx = press(&mut app, "1ka");
    assert!(fx.contains(&load(P1, "a1", "Lofi beats to study to", Mode::Watch)), "nothing plays, so a starts the new Queue");
    assert_eq!(saves(&fx), vec![vec!["a1"]]);
}

#[test]
fn keeping_a_resume_position_saves_the_queue() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 61.5);
    press(&mut app, "j");
    let fx = key(&mut app, Key::Enter); // c3 goes in at a1's row; a1 stops at 61.5
    let saved: Vec<_> = fx.iter().filter_map(|e| match e {
        Effect::SaveQueue(q) => Some(q.entries.iter().map(|e| (e.video.id.clone(), e.resume)).collect::<Vec<_>>()),
        _ => None,
    }).collect();
    assert_eq!(saved, vec![vec![("c3".to_string(), None), ("a1".to_string(), Some(61.5)), ("b2".to_string(), None)]]);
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

// ---- Quality --------------------------------------------------------------

fn load_720_at(player: PlayerId, id: &str, title: &str, start: Option<f64>) -> Effect {
    Effect::Load { player, play: Play { stream: format!("https://stream.test/{id}/watch720"), title: title.into(), mode: Mode::Watch, start } }
}

/// Open the Quality picker and pick 720p, one row below 1080p.
fn pick_720(app: &mut App) -> Vec<Effect> {
    press(app, "Qj");
    key(app, Key::Enter)
}

#[test]
fn q_opens_the_quality_picker_on_the_current_quality() {
    let mut app = home_loaded();
    assert_eq!(app.quality(), Quality::P1080, "Quality starts at 1080p");
    assert_eq!(press(&mut app, "Q"), vec![]);
    assert_eq!(app.input_mode(), InputMode::Quality);
    assert_eq!(app.quality_cursor(), 0);
    press(&mut app, "jjj");
    assert_eq!(app.quality_cursor(), 3, "360p");
    press(&mut app, "jk");
    assert_eq!(app.quality_cursor(), 2);
}

#[test]
fn esc_closes_the_picker_with_no_change() {
    let mut app = playing_a1();
    press(&mut app, "Qj");
    assert_eq!(key(&mut app, Key::Esc), vec![]);
    assert_eq!(app.input_mode(), InputMode::Normal);
    assert_eq!(app.quality(), Quality::P1080);
}

#[test]
fn picking_a_quality_saves_it_and_restarts_the_active_video_where_it_is() {
    let mut app = playing_a1();
    at(&mut app, P1, "a1", Mode::Watch, 42.0);
    let fx = pick_720(&mut app);
    assert_eq!(
        fx,
        vec![Effect::SaveQuality(Quality::P720), load_720_at(P1, "a1", "Lofi beats to study to", Some(42.0))]
    );
    assert_eq!(app.input_mode(), InputMode::Normal);
    assert_eq!(app.quality(), Quality::P720);
}

#[test]
fn a_second_quality_change_before_the_next_poll_keeps_the_position() {
    let mut app = playing_a1();
    at(&mut app, P1, "a1", Mode::Watch, 42.0);
    pick_720(&mut app);
    press(&mut app, "Qk"); // back to 1080p before any poll of the 720p Stream
    assert_eq!(
        key(&mut app, Key::Enter),
        vec![Effect::SaveQuality(Quality::P1080), load_at(P1, "a1", "Lofi beats to study to", Mode::Watch, 42.0)]
    );
}

#[test]
fn a_quality_change_right_after_a_resume_starts_at_the_resume_position() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    at(&mut app, P1, "a1", Mode::Watch, 61.5);
    press(&mut app, "5j");
    key(&mut app, Key::Enter); // b2
    at(&mut app, P1, "b2", Mode::Watch, 10.0);
    press(&mut app, "k");
    key(&mut app, Key::Enter); // a1 again, at 61.5; no poll of it yet
    assert_eq!(
        pick_720(&mut app),
        vec![Effect::SaveQuality(Quality::P720), load_720_at(P1, "a1", "Lofi beats to study to", Some(61.5))]
    );
}

/// More than 4 hours of Ticks: every Stream looked up so far is too old.
const FOUR_HOURS: usize = 4 * 60 * 60 * 10 + 1;

#[test]
fn a_quality_change_on_an_old_stream_looks_it_up_then_restarts_where_the_video_is() {
    let mut app = playing_a1();
    tick(&mut app, FOUR_HOURS);
    at(&mut app, P1, "a1", Mode::Watch, 42.0);
    assert_eq!(pick_720(&mut app), vec![Effect::SaveQuality(Quality::P720), Effect::Resolve("a1".into())]);
    at(&mut app, P1, "a1", Mode::Watch, 50.0); // the Video plays on during the lookup
    assert_eq!(resolve_ok(&mut app, "a1"), vec![load_720_at(P1, "a1", "Lofi beats to study to", Some(50.0))]);
}

#[test]
fn picking_a_quality_with_nothing_playing_only_saves_it() {
    let mut app = home_loaded();
    assert_eq!(pick_720(&mut app), vec![Effect::SaveQuality(Quality::P720)]);
}

#[test]
fn a_listen_video_does_not_restart_for_a_new_quality() {
    let mut app = home_loaded();
    resolve_ok(&mut app, "a1");
    press(&mut app, "l");
    at(&mut app, P1, "a1", Mode::Listen, 42.0);
    assert_eq!(pick_720(&mut app), vec![Effect::SaveQuality(Quality::P720)]);
}

#[test]
fn a_later_queue_video_plays_in_the_new_quality() {
    let mut app = home_loaded();
    resolve_ok(&mut app, "a1");
    resolve_ok(&mut app, "b2");
    press(&mut app, "a"); // the Queue starts on a1 at 1080p
    press(&mut app, "ja");
    pick_720(&mut app);
    // a1 restarted at 720p, so its end comes for the 720p Stream.
    let fx = app.update(Msg::PlayerStatus {
        player: P1,
        result: Ok(Status {
            stream: Some("https://stream.test/a1/watch720".into()),
            ended: true,
            ..Default::default()
        }),
    });
    assert_eq!(no_saves(fx), vec![load_720_at(P1, "b2", "Rainy jazz cafe", None)]);
}

#[test]
fn a_saved_quality_is_used_from_the_start() {
    let (mut app, _) = App::with_saved(Saved { quality: Quality::P720, ..Default::default() });
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(three()) });
    resolve_ok(&mut app, "a1");
    let fx = no_saves(key(&mut app, Key::Enter));
    assert_eq!(
        fx,
        vec![Effect::StartPlayer { player: P1, play: Play { stream: "https://stream.test/a1/watch720".into(), title: "Lofi beats to study to".into(), mode: Mode::Watch, start: None } }]
    );
    press(&mut app, "Q");
    assert_eq!(app.quality_cursor(), 1, "the picker opens on 720p");
}

#[test]
fn the_picker_knows_how_tall_the_playing_video_goes() {
    let mut app = home_loaded();
    assert_eq!(app.playing_tops_out(), None, "nothing plays");
    app.update(Msg::Resolved {
        id: "a1".into(),
        result: Ok(Resolved {
            watch: vec![WatchStream { height: 480, url: "https://stream.test/a1/watch480".into() }],
            ..resolved("a1")
        }),
    });
    key(&mut app, Key::Enter);
    assert_eq!(app.playing_tops_out(), Some(480));
}

// ---- the TV Player -----------------------------------------------------------

use kinetube::domain::{FoundTv, KinetubeApp};

fn living_room() -> Tv {
    Tv { address: "192.168.1.172:8060".into(), serial: "X026009ABC12".into() }
}

/// Home loaded and all three Videos resolved, with the TV saved by an earlier run.
fn with_tv() -> App {
    let (mut app, _) = App::with_saved(Saved { tv: Some(living_room()), ..Default::default() });
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(three()) });
    for id in ["a1", "b2", "c3"] {
        resolve_ok(&mut app, id);
    }
    app
}

fn start_tv(player: PlayerId, id: &str, title: &str) -> Effect {
    Effect::StartTvPlayer { player, tv: living_room(), play: Play { stream: stream(id, Mode::Watch), title: title.into(), mode: Mode::Watch, start: None } }
}

#[test]
fn t_starts_a_tv_player_on_the_saved_tv_and_makes_it_active() {
    let mut app = with_tv();
    assert_eq!(no_saves(press(&mut app, "t")), vec![start_tv(P1, "a1", "Lofi beats to study to")]);
    assert_eq!(app.active_player(), Some(P1));
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "j");
    assert_eq!(no_saves(press(&mut app, "a")), vec![], "the TV plays a1, so b2 waits in the Queue");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)], "Enter goes to the TV");
}

#[test]
fn the_queue_advances_on_the_tv() {
    let mut app = with_tv();
    press(&mut app, "t");
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "j");
    press(&mut app, "a");
    press(&mut app, "j");
    press(&mut app, "a");
    press(&mut app, "5j");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)], "the Queue plays on the TV");
    assert_eq!(no_saves(ended(&mut app, P1, "b2", Mode::Watch)), vec![load(P1, "c3", "Synthwave for coding", Mode::Watch)]);
    assert_eq!(queue_ids(&app), vec!["a1", "c3"]);
}

#[test]
fn p_switches_between_the_tv_and_iina() {
    let mut app = with_tv();
    key(&mut app, Key::Enter);
    assert_eq!(
        no_saves(press(&mut app, "jt")),
        vec![Effect::FetchThumbnail("b2".into()), Effect::Stop(P1), start_tv(P2, "b2", "Rainy jazz cafe")],
        "a1 is a Queue entry, and the Queue plays in one place only"
    );
    press(&mut app, "p");
    assert_eq!(app.active_player(), Some(P1));
    assert_eq!(key(&mut app, Key::Right), vec![Effect::Seek(P1, 10.0)]);
    press(&mut app, "p");
    assert_eq!(key(&mut app, Key::Char(
' '
)), vec![Effect::TogglePause(P2)]);
}

fn last_log(app: &App) -> String {
    app.log().last().map(|l| l.text.clone()).unwrap_or_default()
}

#[test]
fn l_with_the_tv_active_only_writes_a_log_line() {
    let mut app = with_tv();
    press(&mut app, "t");
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "j");
    assert_eq!(press(&mut app, "l"), vec![]);
    assert_eq!(last_log(&app), "Listen plays on this computer only");
}

#[test]
fn a_listen_queue_entry_plays_in_watch_on_the_tv() {
    let mut app = with_tv();
    press(&mut app, "t");
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "j");
    press(&mut app, "A");
    press(&mut app, "5j");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    assert_eq!(last_log(&app), "“Rainy jazz cafe” plays in Watch: Listen plays on this computer only");
}

/// The TV reports that its kinetube app exited while on this Stream.
fn app_exited(app: &mut App, player: PlayerId, id: &str) -> Vec<Effect> {
    app.update(Msg::PlayerStatus {
        player,
        result: Ok(Status { stream: Some(stream(id, Mode::Watch)), stopped: true, ..Default::default() }),
    })
}

#[test]
fn an_exited_tv_app_keeps_the_queue_and_the_next_play_starts_it_again() {
    let mut app = with_tv();
    press(&mut app, "t");
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "j");
    press(&mut app, "a");
    press(&mut app, "j");
    press(&mut app, "a");
    press(&mut app, "5j");
    key(&mut app, Key::Enter);
    at(&mut app, P1, "b2", Mode::Watch, 42.0);
    let fx = app_exited(&mut app, P1, "b2");
    assert_eq!(no_saves(fx), vec![], "nothing plays next");
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"], "the Queue is kept");
    assert_eq!(app.queue()[1].resume, Some(42.0), "where b2 stopped");
    assert_eq!(app.queue_playing_row(), None);
    assert_eq!(app.active_player(), Some(P1), "the TV Player stays");
    assert_eq!(no_saves(app_exited(&mut app, P1, "b2")), vec![], "a later poll changes nothing");
    assert_eq!(
        no_saves(key(&mut app, Key::Enter)),
        vec![load_at(P1, "b2", "Rainy jazz cafe", Mode::Watch, 42.0)],
        "starting the Queue again goes to the TV, which opens its app"
    );
}

fn found(tv: Tv, name: &str, has_app: bool) -> FoundTv {
    let app = if has_app { KinetubeApp::Installed } else { KinetubeApp::DeveloperModeOff };
    FoundTv { tv, name: name.into(), app }
}

fn express() -> FoundTv {
    let tv = Tv { address: "192.168.1.130:8060".into(), serial: "X0EXPRESS".into() };
    FoundTv { tv, name: "Roku Express".into(), app: KinetubeApp::NotInstalled }
}

#[test]
fn the_first_t_scans_for_a_tv_with_the_app_and_saves_it() {
    let mut app = all_resolved();
    assert_eq!(press(&mut app, "t"), vec![Effect::FindTvs]);
    assert_eq!(app.active_player(), None);
    let fx = app.update(Msg::TvsFound(vec![express(), found(living_room(), "Living Room", true)]));
    assert_eq!(no_saves(fx), vec![Effect::SaveTv(living_room()), start_tv(P1, "a1", "Lofi beats to study to")]);
}

#[test]
fn a_scan_without_a_tv_with_the_app_says_so_in_the_log() {
    let mut app = all_resolved();
    press(&mut app, "t");
    assert_eq!(app.update(Msg::TvsFound(vec![express()])), vec![]);
    assert_eq!(last_log(&app), "No Roku with the kinetube app answered (Roku Express: kinetube app not installed)");
    assert_eq!(app.update(Msg::TvsFound(vec![])), vec![], "nobody waits for a second scan");
}

#[test]
fn a_saved_tv_that_does_not_answer_is_scanned_for_once() {
    let mut app = with_tv();
    press(&mut app, "t");
    let fx = app.update(Msg::PlayerStarted { player: P1, result: Err("the TV did not answer".into()) });
    assert_eq!(fx, vec![Effect::ForgetPlayer(P1), Effect::FindTvs]);
    assert_eq!(app.active_player(), None);
    let moved = Tv { address: "192.168.1.99:8060".into(), ..living_room() };
    let fx = app.update(Msg::TvsFound(vec![found(moved.clone(), "Living Room", true)]));
    let start = Effect::StartTvPlayer { player: P2, tv: moved.clone(), play: Play { stream: stream("a1", Mode::Watch), title: "Lofi beats to study to".into(), mode: Mode::Watch, start: None } };
    assert_eq!(fx, vec![Effect::SaveTv(moved), start]);
    assert_eq!(app.update(Msg::PlayerStarted { player: P2, result: Err("the TV did not answer".into()) }), vec![Effect::ForgetPlayer(P2)], "no second scan");
}

#[test]
fn a_t_tried_again_after_a_scan_keeps_a_stopped_queue_stopped() {
    let mut app = saved_queue_a1_half_watched_b2(Some(living_room()));
    press(&mut app, "jjt"); // c3, not in the Queue
    app.update(Msg::PlayerStarted { player: P1, result: Err("the TV did not answer".into()) });
    let fx = app.update(Msg::TvsFound(vec![found(living_room(), "Living Room", true)]));
    assert_eq!(no_saves(fx), vec![Effect::SaveTv(living_room()), start_tv(P2, "c3", "Synthwave for coding")]);
    app.update(Msg::PlayerStarted { player: P2, result: Ok(()) });
    assert_eq!(queue_ids(&app), vec!["c3", "a1", "b2"]);
    assert_eq!(no_saves(ended(&mut app, P2, "c3", Mode::Watch)), vec![], "the Queue was stopped, so it stops again");
}

#[test]
fn a_t_tried_again_after_a_scan_keeps_a_playing_queue_going() {
    let mut app = with_tv();
    key(&mut app, Key::Enter); // a1 on this computer
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "ja"); // b2: the Queue goes on after a1
    press(&mut app, "jt"); // c3 on the TV
    app.update(Msg::PlayerStarted { player: P2, result: Err("the TV did not answer".into()) });
    app.update(Msg::TvsFound(vec![found(living_room(), "Living Room", true)]));
    let p3 = PlayerId(3);
    app.update(Msg::PlayerStarted { player: p3, result: Ok(()) });
    assert_eq!(queue_ids(&app), vec!["c3", "a1", "b2"]);
    assert_eq!(no_saves(ended(&mut app, p3, "c3", Mode::Watch)), vec![load(p3, "a1", "Lofi beats to study to", Mode::Watch)]);
}

// ---- switching between TVs ----------------------------------------------------

fn bedroom() -> Tv {
    Tv { address: "192.168.1.180:8060".into(), serial: "X0BEDROOM".into() }
}

/// The TV Player plays a1 on the Living Room TV.
fn tv_playing() -> App {
    let mut app = with_tv();
    press(&mut app, "t");
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    app
}

#[test]
fn t_with_a_tv_player_running_opens_the_tv_list_and_scans() {
    let mut app = tv_playing();
    assert_eq!(press(&mut app, "t"), vec![Effect::FindTvs]);
    assert_eq!(app.input_mode(), InputMode::Tvs);
    assert_eq!(app.tv_list(), None, "still scanning");
}

fn three_rokus() -> Vec<FoundTv> {
    vec![express(), found(living_room(), "Living Room", true), found(bedroom(), "Bedroom", true)]
}

#[test]
fn the_scan_fills_the_tv_list_with_the_cursor_on_the_current_tv() {
    let mut app = tv_playing();
    press(&mut app, "t");
    assert_eq!(app.update(Msg::TvsFound(three_rokus())), vec![]);
    assert_eq!(app.tv_list(), Some(&three_rokus()[..]));
    assert_eq!(app.tv_cursor(), 1, "the Living Room TV plays now");
    assert_eq!(app.input_mode(), InputMode::Tvs);
}

#[test]
fn esc_closes_the_tv_list_and_changes_nothing() {
    let mut app = tv_playing();
    press(&mut app, "t");
    app.update(Msg::TvsFound(three_rokus()));
    press(&mut app, "j");
    assert_eq!(key(&mut app, Key::Esc), vec![]);
    assert_eq!(app.input_mode(), InputMode::Normal);
    assert_eq!(app.saved_tv(), Some(&living_room()));
    assert_eq!(app.active_player(), Some(P1));
}

#[test]
fn a_roku_without_the_app_cannot_be_picked() {
    let mut app = tv_playing();
    press(&mut app, "t");
    app.update(Msg::TvsFound(three_rokus()));
    press(&mut app, "kk");
    assert_eq!(app.tv_cursor(), 0, "the Roku Express row");
    assert_eq!(key(&mut app, Key::Enter), vec![]);
    assert_eq!(app.input_mode(), InputMode::Tvs, "the list stays open");
    assert_eq!(app.message(), Some("Roku Express: kinetube app not installed"));
    assert_eq!(app.saved_tv(), Some(&living_room()));
}

#[test]
fn picking_another_tv_saves_it_and_continues_the_video_there() {
    let mut app = tv_playing();
    at(&mut app, P1, "a1", Mode::Watch, 83.0);
    press(&mut app, "t");
    app.update(Msg::TvsFound(three_rokus()));
    press(&mut app, "j");
    let start = Effect::StartTvPlayer { player: P2, tv: bedroom(), play: Play { stream: stream("a1", Mode::Watch), title: "Lofi beats to study to".into(), mode: Mode::Watch, start: Some(83.0) } };
    assert_eq!(key(&mut app, Key::Enter), vec![Effect::SaveTv(bedroom()), Effect::Stop(P1), Effect::ForgetPlayer(P1), start]);
    assert_eq!(app.input_mode(), InputMode::Normal);
    assert_eq!(app.saved_tv(), Some(&bedroom()));
    assert_eq!(app.active_player(), Some(P2));
    assert_eq!(app.player_count(), (1, 1), "the old TV Player is gone");
}

#[test]
fn the_queue_goes_on_on_the_new_tv() {
    let mut app = tv_playing();
    press(&mut app, "j");
    press(&mut app, "a");
    press(&mut app, "j");
    press(&mut app, "a");
    press(&mut app, "5j");
    key(&mut app, Key::Enter);
    at(&mut app, P1, "b2", Mode::Watch, 42.0);
    press(&mut app, "t");
    app.update(Msg::TvsFound(three_rokus()));
    press(&mut app, "j");
    key(&mut app, Key::Enter);
    app.update(Msg::PlayerStarted { player: P2, result: Ok(()) });
    assert_eq!(app.queue_playing_row(), Some(1));
    assert_eq!(no_saves(ended(&mut app, P2, "b2", Mode::Watch)), vec![load(P2, "c3", "Synthwave for coding", Mode::Watch)]);
}

/// The Queue plays b2 on the Living Room TV, with c3 after it, and the TV
/// list is open on the Bedroom TV after `FOUR_HOURS`: every Stream is old.
fn old_streams_and_the_bedroom_tv_picked() -> (App, Vec<Effect>) {
    let mut app = tv_playing();
    press(&mut app, "jaja5j");
    key(&mut app, Key::Enter); // the Queue plays b2
    tick(&mut app, FOUR_HOURS);
    at(&mut app, P1, "b2", Mode::Watch, 42.0);
    press(&mut app, "t");
    app.update(Msg::TvsFound(three_rokus()));
    press(&mut app, "j");
    let fx = key(&mut app, Key::Enter);
    (app, fx)
}

#[test]
fn switching_tvs_on_an_old_stream_looks_it_up_first_and_the_old_tv_plays_on() {
    let (mut app, fx) = old_streams_and_the_bedroom_tv_picked();
    assert_eq!(
        fx,
        vec![Effect::SaveTv(bedroom()), Effect::Resolve("b2".into())],
        "it races the Prefetch that started when b2's Stream got old"
    );
    assert_eq!(app.active_player(), Some(P1), "the old TV plays on during the lookup");
    assert_eq!(app.queue_playing_row(), Some(1));
    at(&mut app, P1, "b2", Mode::Watch, 50.0);
    let start = Effect::StartTvPlayer { player: P2, tv: bedroom(), play: Play { stream: stream("b2", Mode::Watch), title: "Rainy jazz cafe".into(), mode: Mode::Watch, start: Some(50.0) } };
    assert_eq!(
        no_saves(resolve_ok(&mut app, "b2")),
        vec![Effect::Stop(P1), Effect::ForgetPlayer(P1), start],
        "the Video continues on the new TV where it has got to"
    );
    assert_eq!(app.active_player(), Some(P2));
}

#[test]
fn the_queue_goes_on_after_a_switch_that_waited_for_a_stream() {
    let (mut app, _) = old_streams_and_the_bedroom_tv_picked();
    resolve_ok(&mut app, "b2");
    app.update(Msg::PlayerStarted { player: P2, result: Ok(()) });
    assert_eq!(app.queue_playing_row(), Some(1));
    assert_eq!(resolves(ended(&mut app, P2, "b2", Mode::Watch)), vec![Effect::Resolve("c3".into())]);
    assert_eq!(resolve_ok(&mut app, "c3"), vec![load(P2, "c3", "Synthwave for coding", Mode::Watch)]);
}

#[test]
fn a_failed_lookup_for_a_tv_switch_leaves_the_old_tv_playing() {
    let (mut app, _) = old_streams_and_the_bedroom_tv_picked();
    let fx = app.update(Msg::Resolved { id: "b2".into(), result: Err("Video unavailable".into()) });
    assert_eq!(fx, vec![]);
    assert!(app.message().unwrap().contains("Video unavailable"));
    assert_eq!(app.active_player(), Some(P1));
    assert_eq!(app.queue_playing_row(), Some(1), "the Queue still plays on the old TV");
    press(&mut app, "j");
    assert_eq!(no_saves(press(&mut app, "a")), vec![], "a adds to the playing Queue");
}

#[test]
fn picking_the_tv_that_plays_now_changes_nothing() {
    let mut app = tv_playing();
    press(&mut app, "t");
    app.update(Msg::TvsFound(three_rokus()));
    assert_eq!(key(&mut app, Key::Enter), vec![]);
    assert_eq!(app.input_mode(), InputMode::Normal);
    assert_eq!(app.active_player(), Some(P1));
}

// ---- Prefetch of the Queue --------------------------------------------------

/// Home loaded, with the Queue b2, c3 saved by an earlier run. Nothing plays.
fn saved_queue_b2_c3() -> App {
    let queue = vec![
        QueueEntry { video: video("b2", "Rainy jazz cafe", "Cafe Music"), mode: Mode::Watch, resume: None },
        QueueEntry { video: video("c3", "Synthwave for coding", "Neon"), mode: Mode::Watch, resume: None },
    ];
    let (mut app, _) = App::with_saved(Saved { queue: SavedQueue { entries: queue, current: 0 }, ..Default::default() });
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(three()) });
    app
}

/// The saved Queue b2, c3 with fresh Streams, and Enter on its row 1 with
/// nothing playing.
fn b2_played_from_a_stopped_queue() -> App {
    let mut app = saved_queue_b2_c3();
    for id in ["b2", "c3"] {
        resolve_ok(&mut app, id);
    }
    press(&mut app, "5");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![start(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    app
}

#[test]
fn enter_on_a_queue_row_with_the_queue_stopped_plays_it_then_stops() {
    let mut app = b2_played_from_a_stopped_queue();
    assert_eq!(no_saves(ended(&mut app, P1, "b2", Mode::Watch)), vec![], "the Queue was stopped, so it stops again");
    assert_eq!(queue_ids(&app), vec!["c3"]);
    assert_eq!(app.current_entry(), Some(0), "c3 plays when the Queue starts again");
    assert_eq!(app.queue_playing_row(), None);
}

#[test]
fn enter_on_a_queue_row_with_the_queue_stopped_then_a_continues_the_queue() {
    let mut app = b2_played_from_a_stopped_queue();
    press(&mut app, "1a"); // a1
    assert_eq!(no_saves(ended(&mut app, P1, "b2", Mode::Watch)), vec![load(P1, "c3", "Synthwave for coding", Mode::Watch)]);
}

#[test]
fn queue_entries_are_prefetched_one_at_a_time_in_queue_order() {
    let mut app = saved_queue_b2_c3();
    assert_eq!(resolves(tick(&mut app, 1)), vec![Effect::Prefetch("b2".into())]);
    assert_eq!(resolves(tick(&mut app, 3)), vec![], "b2 is still being looked up");
    resolve_ok(&mut app, "b2");
    assert_eq!(resolves(tick(&mut app, 1)), vec![Effect::Prefetch("c3".into())]);
    resolve_ok(&mut app, "c3");
    assert_eq!(resolves(tick(&mut app, 3)), vec![], "every Queue entry has a fresh Stream");
}

#[test]
fn the_queue_waits_while_another_lookup_runs() {
    let mut app = saved_queue_b2_c3();
    assert_eq!(resolves(key(&mut app, Key::Enter)), vec![Effect::Resolve("a1".into())]);
    assert_eq!(resolves(tick(&mut app, 3)), vec![], "a1's lookup runs");
    resolve_ok(&mut app, "a1");
    assert_eq!(resolves(tick(&mut app, 1)), vec![Effect::Prefetch("b2".into())]);
}

#[test]
fn a_queue_prefetch_is_not_cancelled_when_the_cursor_rests_elsewhere() {
    let mut app = saved_queue_b2_c3();
    assert_eq!(resolves(tick(&mut app, 1)), vec![Effect::Prefetch("b2".into())]);
    let fx = tick(&mut app, PREFETCH_REST);
    assert!(!fx.contains(&Effect::CancelPrefetch("b2".into())), "{fx:?}");
    assert_eq!(resolves(fx), vec![], "a1 waits: only one Prefetch at a time");
    resolve_ok(&mut app, "b2");
    assert_eq!(resolves(tick(&mut app, 1)), vec![Effect::Prefetch("a1".into())], "the cursor's Video comes before the rest of the Queue");
}

#[test]
fn the_queue_is_prefetched_from_the_current_entry_downwards_then_above_it() {
    let queue = ["a1", "b2", "c3"]
        .map(|id| QueueEntry { video: video(id, id, "Somebody"), mode: Mode::Watch, resume: None })
        .to_vec();
    let (mut app, _) = App::with_saved(Saved { queue: SavedQueue { entries: queue, current: 0 }, ..Default::default() });
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(three()) });
    press(&mut app, "5j");
    assert_eq!(resolves(key(&mut app, Key::Enter)), vec![Effect::Resolve("b2".into())], "the Queue starts at b2");
    resolve_ok(&mut app, "b2");
    assert_eq!(resolves(tick(&mut app, 1)), vec![Effect::Prefetch("c3".into())]);
    resolve_ok(&mut app, "c3");
    assert_eq!(resolves(tick(&mut app, 1)), vec![Effect::Prefetch("a1".into())]);
}

#[test]
fn a_queue_entry_whose_lookup_failed_is_not_prefetched_again() {
    let mut app = saved_queue_b2_c3();
    tick(&mut app, 1);
    app.update(Msg::Resolved { id: "b2".into(), result: Err("Video unavailable".into()) });
    assert_eq!(resolves(tick(&mut app, 1)), vec![Effect::Prefetch("c3".into())]);
    resolve_ok(&mut app, "c3");
    assert_eq!(resolves(tick(&mut app, 3)), vec![]);
}

#[test]
fn a_queue_entry_whose_stream_got_old_is_prefetched_again() {
    let mut app = saved_queue_b2_c3();
    for id in ["b2", "c3"] {
        tick(&mut app, 1);
        resolve_ok(&mut app, id);
    }
    press(&mut app, "5"); // no Video under the cursor to Prefetch
    assert_eq!(resolves(tick(&mut app, FOUR_HOURS)), vec![Effect::Prefetch("b2".into())]);
}

/// Home loaded, a1 b2 c3 in the Queue, and c3, the Current entry, plays.
fn queue_abc_current_c3() -> App {
    let mut app = home_loaded();
    press(&mut app, "a");
    press(&mut app, "ja");
    press(&mut app, "ja");
    for id in ["a1", "b2", "c3"] {
        resolve_ok(&mut app, id);
    }
    press(&mut app, "5jj");
    key(&mut app, Key::Enter);
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    app
}

#[test]
fn switching_to_the_queue_tab_puts_the_cursor_on_the_current_entry() {
    let mut app = queue_abc_current_c3();
    press(&mut app, "g1");
    assert_eq!(app.current_entry(), Some(2), "setup");
    press(&mut app, "5");
    assert_eq!(app.cursor(), 2, "c3, not row 1");
}

#[test]
fn enter_on_row_3_plays_row_3_and_keeps_the_rows_above() {
    let mut app = home_loaded();
    press(&mut app, "a");
    press(&mut app, "ja");
    press(&mut app, "ja");
    for id in ["a1", "b2", "c3"] {
        resolve_ok(&mut app, id);
    }
    press(&mut app, "5jj");
    let fx = no_saves(key(&mut app, Key::Enter));
    assert!(fx.iter().any(|e| matches!(e, Effect::StartPlayer { play, .. } | Effect::Load { play, .. } if play.stream == stream("c3", Mode::Watch))), "{fx:?}");
    assert_eq!(queue_ids(&app), ["a1", "b2", "c3"]);
    assert_eq!(app.current_entry(), Some(2));
}

#[test]
fn a_on_a_video_in_the_queue_changes_nothing_and_says_so() {
    let mut app = playing_a1();
    press(&mut app, "j");
    press(&mut app, "a"); // b2 joins the Queue
    assert_eq!(press(&mut app, "a"), vec![], "no save, no lookup");
    assert_eq!(queue_ids(&app), vec!["a1", "b2"]);
    assert_eq!(app.message(), Some("Already in the Queue"));
}

#[test]
fn a_with_nothing_playing_starts_the_queue_at_the_current_entry() {
    let queue = vec![
        QueueEntry { video: video("b2", "Rainy jazz cafe", "Cafe Music"), mode: Mode::Watch, resume: None },
        QueueEntry { video: video("c3", "Synthwave for coding", "Neon"), mode: Mode::Watch, resume: None },
    ];
    let (mut app, _) = App::with_saved(Saved { queue: SavedQueue { entries: queue, current: 0 }, ..Default::default() });
    app.update(Msg::FeedLoaded { feed: Feed::Home, result: Ok(three()) });
    resolve_ok(&mut app, "a1");
    resolve_ok(&mut app, "c3");
    press(&mut app, "5j");
    key(&mut app, Key::Enter); // c3, row 2 of 3 after a1 joins below
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    app.update(Msg::PlayerStatus { player: P1, result: Err("player closed".into()) });
    assert_eq!(app.queue_playing_row(), None);
    press(&mut app, "1");
    assert_eq!(
        no_saves(press(&mut app, "a")),
        vec![start(P2, "c3", "Synthwave for coding", Mode::Watch)],
        "a1 joins at the end, and the Queue starts at the Current entry"
    );
    assert_eq!(queue_ids(&app), vec!["b2", "c3", "a1"]);
    assert_eq!(app.queue_playing_row(), Some(1));
}

#[test]
fn a_on_an_empty_queue_plays_the_video_just_added() {
    let mut app = all_resolved();
    press(&mut app, "j");
    assert_eq!(
        no_saves(press(&mut app, "a")),
        vec![start(P1, "b2", "Rainy jazz cafe", Mode::Watch)]
    );
    assert_eq!(queue_ids(&app), vec!["b2"]);
}

#[test]
fn capital_j_and_k_move_the_queue_row_and_the_cursor_follows() {
    let mut app = queue_b2_c3_while_a1_plays();
    press(&mut app, "5j"); // cursor on b2
    press(&mut app, "J");
    assert_eq!(queue_ids(&app), vec!["a1", "c3", "b2"]);
    press(&mut app, "k"); // the cursor was on row 3, now row 2
    assert_eq!(queue_ids(&app), vec!["a1", "c3", "b2"], "k only moves the cursor");
    press(&mut app, "j");
    press(&mut app, "K");
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"]);
    press(&mut app, "K");
    assert_eq!(queue_ids(&app), vec!["b2", "a1", "c3"], "the cursor followed b2 up");
}

#[test]
fn capital_j_on_the_last_row_and_k_on_the_first_change_nothing() {
    let mut app = queue_b2_c3_while_a1_plays();
    press(&mut app, "5");
    assert_eq!(press(&mut app, "K"), vec![]);
    press(&mut app, "G");
    assert_eq!(press(&mut app, "J"), vec![]);
    assert_eq!(queue_ids(&app), vec!["a1", "b2", "c3"]);
}

#[test]
fn moving_rows_keeps_the_current_entry_with_its_video() {
    let mut app = queue_b2_c3_while_a1_plays();
    assert_eq!(app.current_entry(), Some(0));
    press(&mut app, "5J"); // the cursor is on the Current entry a1
    assert_eq!(queue_ids(&app), vec!["b2", "a1", "c3"]);
    assert_eq!(app.current_entry(), Some(1));
    press(&mut app, "J");
    assert_eq!(app.current_entry(), Some(2));
    assert_eq!(queue_ids(&app), vec!["b2", "c3", "a1"]);
    press(&mut app, "ggJJ"); // b2 moves down past c3 and a1
    assert_eq!(queue_ids(&app), vec!["c3", "a1", "b2"]);
    assert_eq!(app.current_entry(), Some(1), "a1 is still the Current entry");
}

#[test]
fn every_row_move_saves_the_queue() {
    let mut app = queue_b2_c3_while_a1_plays();
    press(&mut app, "5");
    assert_eq!(saves(&press(&mut app, "J")), vec![vec!["b2", "a1", "c3"]]);
    assert_eq!(saves(&press(&mut app, "K")), vec![vec!["a1", "b2", "c3"]]);
}

#[test]
fn moving_rows_never_changes_what_plays() {
    let mut app = queue_b2_c3_while_a1_plays();
    assert_eq!(no_saves(press(&mut app, "5J")), vec![]);
    // a1 is now row 2; when it ends, c3 follows it.
    assert_eq!(no_saves(ended(&mut app, P1, "a1", Mode::Watch)), vec![load(P1, "c3", "Synthwave for coding", Mode::Watch)]);
}

#[test]
fn d_on_the_playing_current_entry_sends_nothing_to_the_player_and_the_next_row_plays_after() {
    let mut app = queue_b2_c3_while_a1_plays();
    assert_eq!(no_saves(press(&mut app, "5d")), vec![]);
    assert_eq!(app.current_entry(), Some(0));
    assert_eq!(queue_ids(&app), vec!["b2", "c3"]);
    assert_eq!(ended(&mut app, P1, "a1", Mode::Watch), vec![load(P1, "b2", "Rainy jazz cafe", Mode::Watch)]);
}

#[test]
fn capital_c_while_a_video_plays_sends_nothing_to_the_player_and_nothing_follows() {
    let mut app = queue_b2_c3_while_a1_plays();
    assert_eq!(no_saves(press(&mut app, "5Cy")), vec![]);
    assert_eq!(no_saves(ended(&mut app, P1, "a1", Mode::Watch)), vec![], "the Video ended, nothing follows");
}

// ---- the Current entry is saved with the Queue (#32) -------------------------

/// The Current entry rows among the Queue saves in `fx`.
fn saved_currents(fx: &[Effect]) -> Vec<usize> {
    fx.iter().filter_map(|e| if let Effect::SaveQueue(q) = e { Some(q.current) } else { None }).collect()
}

#[test]
fn skipping_with_no_position_saves_the_new_current_entry() {
    let mut app = all_resolved();
    press(&mut app, "aja"); // the Queue: a1 (playing), b2
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    let fx = press(&mut app, "n"); // no Now Playing position: no row changes
    assert_eq!(saved_currents(&fx), vec![1]);
}

#[test]
fn every_change_to_the_current_entry_saves_it() {
    let mut app = all_resolved();
    press(&mut app, "ajaja"); // a1 plays; b2, c3 follow
    app.update(Msg::PlayerStarted { player: P1, result: Ok(()) });
    press(&mut app, "5");
    // Enter on a Queue row plays it where it stands: no row moves, the Current entry does.
    assert_eq!(saved_currents(&press(&mut app, "jj")), Vec::<usize>::new(), "the cursor alone saves nothing");
    assert_eq!(saved_currents(&key(&mut app, Key::Enter)), vec![2]);
    // J moves the Current entry's row, and it stays with its Video.
    assert_eq!(saved_currents(&press(&mut app, "K")), vec![1]);
    // The Video ends: its entry leaves, and the next row becomes the Current entry.
    let fx = ended(&mut app, P1, "c3", Mode::Watch);
    assert_eq!(saved_currents(&fx).last(), Some(&1));
}

#[test]
fn a_saved_queue_with_its_current_entry_on_row_3_starts_there() {
    let queue = vec![
        QueueEntry { video: video("a1", "One", "Chan"), mode: Mode::Watch, resume: None },
        QueueEntry { video: video("b2", "Two", "Chan"), mode: Mode::Watch, resume: None },
        QueueEntry { video: video("c3", "Three", "Chan"), mode: Mode::Watch, resume: Some(12.0) },
    ];
    let (mut app, fx) = App::with_saved(Saved { queue: SavedQueue { entries: queue, current: 2 }, ..Default::default() });
    assert_eq!(fx, vec![Effect::LoadFeed(Feed::Home)], "nothing plays and nothing is saved");
    assert_eq!(app.current_entry(), Some(2));
    press(&mut app, "5");
    assert_eq!(app.tab(), Tab::Queue);
    assert_eq!(app.cursor(), 2, "the Queue tab opens on the Current entry");
    assert_eq!(no_saves(key(&mut app, Key::Enter)), vec![Effect::Resolve("c3".into())]);
}
