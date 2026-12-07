//! The app core: all behavior, no I/O. `update` takes one `Msg` (a key, a
//! finished lookup, a timer tick) and returns the `Effect`s the runtime must
//! perform. The runtime (main.rs) performs them and feeds results back as
//! more `Msg`s. Terms follow GLOSSARY.md.

use crate::look::Look;
use crate::domain::{Details, Feed, FoundTv, Mode, Play, Quality, QueueEntry, Resolved, SavedQueue, Tv, Video};
use crate::player::Status;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use std::collections::{HashMap, HashSet};

/// The runtime sends `Msg::Tick` this often.
pub const TICK_MS: u64 = 100;
/// The cursor must rest this long (1.5 s) on a Video before it is
/// Prefetched. A lookup costs ~7 s of CPU on the target Macs, so a pause to
/// read a title must not start one.
const PREFETCH_REST_TICKS: u64 = 15;
/// The cursor must rest this long before the Video's Details are fetched.
/// Shorter than Prefetch: a Details fetch is one cheap page request.
const DETAILS_REST_TICKS: u64 = 2;
/// Players are asked for Now Playing this often.
const POLL_EVERY_TICKS: u64 = 5;
/// Streams expire after ~6h; look them up again after 4h.
const STREAM_FRESH_TICKS: u64 = 4 * 60 * 60 * 1000 / TICK_MS;
/// A Video stopped this close to its end counts as ended (ADR 0007).
const END_WINDOW_SECS: f64 = 30.0;

/// Keys the app reacts to, independent of the terminal library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Backspace,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Tab,
    BackTab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PlayerId(pub u32);

#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    Key(Key),
    Tick,
    FeedLoaded { feed: Feed, result: Result<Vec<Video>, String> },
    Resolved { id: String, result: Result<Resolved, String> },
    DetailsLoaded { id: String, result: Result<Details, String> },
    PlayerStarted { player: PlayerId, result: Result<(), String> },
    PlayerStatus { player: PlayerId, result: Result<Status, String> },
    /// A line for the Log, from the runtime.
    Log { text: String, kind: LogKind },
    /// A scan of the home network finished: every Roku that answered.
    TvsFound(Vec<FoundTv>),
    /// Quit kinetube, whatever the input mode (Ctrl-C).
    Quit,
}

/// How a Log line is colored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Info,
    Ok,
    Warn,
    Err,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LogLine {
    /// Ticks since kinetube started.
    pub ticks: u64,
    pub text: String,
    pub kind: LogKind,
}

/// The Log keeps this many lines; older ones are dropped.
pub const LOG_LINES: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    LoadFeed(Feed),
    FetchThumbnail(String),
    /// Fetch Details only, from the watch page. Fast; no Streams.
    FetchDetails(String),
    /// Look up Details and Streams for a Video ID.
    Resolve(String),
    /// A Resolve nobody is waiting for yet. Runs at low CPU priority so it
    /// never slows the UI or a playing Player.
    Prefetch(String),
    /// Stop a Prefetch the cursor has left. A result already on its way
    /// may still arrive; it is kept like any other.
    CancelPrefetch(String),
    /// Start a new Player playing `play`.
    StartPlayer { player: PlayerId, play: Play },
    /// Start a TV Player on `tv`: turn the TV on and open the kinetube app
    /// playing `play`. A TV always plays Watch. Fails with `PlayerStarted`
    /// `Err` when the TV does not answer.
    StartTvPlayer { player: PlayerId, tv: Tv, play: Play },
    /// Scan the home network for Rokus; answered by `Msg::TvsFound`.
    FindTvs,
    /// Play `play` now, replacing the Video the Player is on.
    Load { player: PlayerId, play: Play },
    TogglePause(PlayerId),
    /// Stop as if the Video ended.
    Stop(PlayerId),
    Seek(PlayerId, f64),
    PollStatus(PlayerId),
    /// kinetube is done with this Player: the runtime lets go of it, and its
    /// task ends after the commands already sent to it.
    ForgetPlayer(PlayerId),
    OpenUrl(String),
    CopyText(String),
    /// Remember the Look for the next run.
    SaveLook(Look),
    /// Remember the Queue for the next run. Sent after every change to the
    /// Queue or to its Current entry.
    SaveQueue(SavedQueue),
    /// Remember the Quality for the next run.
    SaveQuality(Quality),
    /// Remember the chosen TV for the next run.
    SaveTv(Tv),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Subscriptions,
    Search,
    WatchLater,
    Queue,
    Channel,
}

impl Tab {
    pub const ALL: [Tab; 6] =
        [Tab::Home, Tab::Subscriptions, Tab::Search, Tab::WatchLater, Tab::Queue, Tab::Channel];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Subscriptions => "Subs",
            Tab::Search => "Search",
            Tab::WatchLater => "Later",
            Tab::Queue => "Queue",
            Tab::Channel => "Channel",
        }
    }

    fn index(self) -> usize {
        Tab::ALL.iter().position(|t| *t == self).unwrap()
    }
}

/// What typed characters do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    /// Keys are commands.
    Normal,
    /// Typing edits the current tab's Filter.
    Filter,
    /// Typing edits a Search query; Enter sends it.
    Search,
    /// "Clear the Queue? (y/n)": `y` clears it, any other key does not.
    ClearQueue,
    /// The Quality picker: `j`/`k` move, Enter picks, Esc closes.
    Quality,
    /// The TV list: the Rokus a scan found. `j`/`k` move, Enter picks one
    /// with the kinetube app, Esc closes.
    Tvs,
}

/// Loading state of a tab's Feed.
#[derive(Debug, Clone, PartialEq)]
pub enum ListState {
    /// No Feed chosen yet (Search before a query, Channel before one is opened).
    Empty,
    Loading,
    Ready,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum DetailsState {
    Unknown,
    Loading,
    Ready(Details),
    Failed(String),
}

#[derive(Debug, Clone)]
struct List {
    feed: Option<Feed>,
    state: ListState,
    videos: Vec<Video>,
    filter: String,
    /// Indices into `videos` that pass the Filter, best match first.
    visible: Vec<usize>,
    /// Index into `visible`.
    cursor: usize,
}

impl List {
    fn new(feed: Option<Feed>) -> Self {
        List {
            feed,
            state: ListState::Empty,
            videos: vec![],
            filter: String::new(),
            visible: vec![],
            cursor: 0,
        }
    }

    fn selected(&self) -> Option<&Video> {
        self.visible.get(self.cursor).map(|&i| &self.videos[i])
    }

    /// Recompute `visible` from the Filter, keeping the selected Video
    /// selected when it still passes.
    fn refilter(&mut self) {
        let keep = self.selected().map(|v| v.id.clone());
        self.visible = if self.filter.trim().is_empty() {
            (0..self.videos.len()).collect()
        } else {
            let pattern =
                Pattern::parse(&self.filter, CaseMatching::Ignore, Normalization::Smart);
            let mut matcher = Matcher::new(Config::DEFAULT);
            let mut buf = Vec::new();
            let mut scored: Vec<(u32, usize)> = self
                .videos
                .iter()
                .enumerate()
                .filter_map(|(i, v)| {
                    let hay = format!("{} {}", v.title, v.channel.as_deref().unwrap_or(""));
                    pattern
                        .score(Utf32Str::new(&hay, &mut buf), &mut matcher)
                        .map(|s| (s, i))
                })
                .collect();
            scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            scored.into_iter().map(|(_, i)| i).collect()
        };
        self.cursor = keep
            .and_then(|id| self.visible.iter().position(|&i| self.videos[i].id == id))
            .unwrap_or(0);
    }
}

/// What a key did in a picker (the Quality picker, the TV list).
enum PickerKey {
    /// `j`/`k` or an arrow moved the cursor, or the key does nothing here.
    Other,
    /// Esc.
    Close,
    /// Enter.
    Pick,
}

/// Handle a picker key: `j`/`k` and the arrows move `cursor` within
/// `rows` rows; Esc and Enter are left to the picker.
fn picker_key(cursor: &mut usize, rows: usize, key: Key) -> PickerKey {
    match key {
        Key::Char('j') | Key::Down => *cursor = (*cursor + 1).min(rows.saturating_sub(1)),
        Key::Char('k') | Key::Up => *cursor = cursor.saturating_sub(1),
        Key::Esc => return PickerKey::Close,
        Key::Enter => return PickerKey::Pick,
        _ => {}
    }
    PickerKey::Other
}

/// Where a requested play goes once its Stream is known.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    /// The Active Player (or a new Player if none is open).
    Active,
    /// Always a new Player.
    NewPlayer,
    /// The TV Player, started on the saved TV if none runs.
    TvPlayer,
}

/// A play (Enter, `l`, `P`, `t`) whose Stream is still being looked up.
#[derive(Debug, Clone)]
struct Pending {
    video: Video,
    mode: Mode,
    target: Target,
}

/// Where the Queue Video that plays stops if it stops now.
#[derive(Debug, Clone, Copy, PartialEq)]
enum StopAt {
    /// Within its last 30 seconds: this counts as its end.
    End,
    /// Before that, at this position in seconds.
    At(f64),
}

impl StopAt {
    /// The Resume position of an entry that stays after this stop.
    fn resume(self) -> Option<f64> {
        match self {
            StopAt::End => None,
            StopAt::At(pos) => Some(pos),
        }
    }
}

/// Whether the Queue plays, which decides what happens when the Video
/// kinetube sent ends or `n` is pressed. The Video that plays is the Queue
/// entry with its ID (`App::queue_playing_row`), or no entry once `d` or `C`
/// removed it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Playing {
    Nothing,
    /// The Queue plays a Video, or waits for the Current entry's Stream.
    /// After that Video, the Current entry plays if `continues`; otherwise
    /// the Player stops.
    Queue { continues: bool },
}

struct PlayerSlot {
    id: PlayerId,
    status: Option<Status>,
    /// A poll was sent and has not answered. Polls wait for it, so a slow
    /// Player never builds a backlog in front of Queue additions.
    polling: bool,
    /// What kinetube last sent to this Player.
    loaded: Option<Loaded>,
    /// A TV Player. It plays only Watch.
    is_tv: bool,
}

/// A Video kinetube sent to a Player, and how it was told to play it.
#[derive(Debug, Clone)]
struct Loaded {
    video: Video,
    play: Play,
}

impl PlayerSlot {
    /// Now Playing, if it is about the Stream kinetube last sent here.
    fn loaded_status(&self) -> Option<&Status> {
        let loaded = self.loaded.as_ref()?;
        self.status.as_ref().filter(|s| s.stream.as_ref() == Some(&loaded.play.stream))
    }

    /// The best known position of the loaded Video: the last poll of its
    /// Stream, or where it was sent to start when no poll has seen it yet.
    fn position(&self) -> Option<f64> {
        match self.loaded_status() {
            Some(s) => s.position,
            None => self.loaded.as_ref()?.play.start,
        }
    }

    /// The loaded Video reached its end.
    fn loaded_ended(&self) -> bool {
        self.loaded_status().is_some_and(|s| s.ended)
    }
}

/// The Player, Stream and Video ID of the Video whose end moves the Queue on.
#[derive(Debug, Clone, PartialEq)]
struct SentStream {
    player: PlayerId,
    stream: String,
    video_id: String,
}

/// A restart in a new Quality, waiting for a fresh Stream of the Video
/// `player` is on.
#[derive(Debug, Clone)]
struct QualityRestart {
    player: PlayerId,
    video_id: String,
}

/// A switch to another TV, waiting for a fresh Stream of the Video the old
/// TV Player `player` is on.
#[derive(Debug, Clone)]
struct TvMove {
    player: PlayerId,
    video_id: String,
}

/// A TV play that waits for the TV: for a scan of the network, or for a
/// TV Player to start.
#[derive(Debug, Clone)]
struct TvWait {
    video: Video,
    /// The TV Player being started, once a TV is known.
    player: Option<PlayerId>,
    /// The network was scanned for this play already. A second failure
    /// only explains itself.
    scanned: bool,
    /// The serial number of the TV a scan should pick first: the saved TV
    /// that did not answer at its old address.
    prefer: Option<String>,
    /// Whether the Queue went on after this Video when the play was first
    /// tried. The failed TV Player stopped the Queue, and a try after a scan
    /// keeps the Queue as it was.
    continues: Option<bool>,
}

/// State an earlier run saved, given to the App at startup.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Saved {
    pub look: Look,
    pub queue: SavedQueue,
    pub quality: Quality,
    /// The TV chosen last time.
    pub tv: Option<Tv>,
}

pub struct App {
    tab: Tab,
    /// One List per Tab, indexed by Tab::index (the Queue tab's stays empty).
    lists: Vec<List>,
    mode: InputMode,
    /// The Search query being typed.
    query: String,
    /// Set when the Search query is for the open Channel.
    query_in_channel: bool,
    message: Option<String>,
    help: bool,
    quit: bool,
    look: Look,
    quality: Quality,
    /// The highlighted row of the Quality picker, an index into `Quality::ALL`.
    quality_cursor: usize,
    log: Vec<LogLine>,

    ticks: u64,
    rest_ticks: u64,
    thumbs_requested: HashSet<String>,
    resolved: HashMap<String, (Resolved, u64)>,
    failed: HashMap<String, String>,
    in_flight: HashSet<String>,
    prefetching: Option<String>,
    /// Whether a play has asked for the running Prefetch's Video, so the
    /// runtime races (or replaces) it. Cleared with `prefetching`.
    prefetch_raced: bool,
    /// Details from the watch page. `Err` falls back to the Stream lookup's.
    fetched_details: HashMap<String, Result<Details, String>>,
    details_in_flight: HashSet<String>,

    /// Plays waiting on a Stream.
    pending_now: Vec<Pending>,

    /// kinetube's one Queue (ADR 0005). Players hold no list of their own.
    queue: Vec<QueueEntry>,
    /// The Queue changed during this `update`; it ends with a save.
    queue_unsaved: bool,
    /// The Current entry, as a row: the Queue row that plays, or that plays
    /// next when the Queue starts. One past the last row once the Queue ran
    /// out.
    current: usize,
    playing: Playing,
    /// The Queue waits for this Video's Stream before it plays.
    queue_waits_for: Option<String>,
    /// A Quality change waits for a fresh Stream before its restart.
    quality_restart: Option<QualityRestart>,
    /// A switch to another TV waits for a fresh Stream.
    tv_move: Option<TvMove>,
    /// The Player and Stream of the Video kinetube last sent. Its end moves
    /// the Queue on.
    last_sent: Option<SentStream>,
    players: Vec<PlayerSlot>,
    active: Option<PlayerId>,
    next_player: u32,
    queue_cursor: usize,

    /// The TV that TV Players play on, once one is chosen. Saved between runs.
    saved_tv: Option<Tv>,
    tv_wait: Option<TvWait>,
    /// The TV list's Rokus, `None` while the scan runs.
    tv_list: Option<Vec<FoundTv>>,
    /// The highlighted row of the TV list.
    tv_cursor: usize,
}

impl App {
    pub fn new() -> (App, Vec<Effect>) {
        App::with_look(Look::default())
    }

    /// Start with a Look saved by an earlier run.
    pub fn with_look(look: Look) -> (App, Vec<Effect>) {
        App::with_saved(Saved { look, ..Default::default() })
    }

    /// Start with the Look and Queue saved by an earlier run. The Queue
    /// waits on the Queue tab; it does not start playing.
    pub fn with_saved(saved: Saved) -> (App, Vec<Effect>) {
        let Saved { look, queue, quality, tv } = saved;
        let queue_len = queue.entries.len();
        let lists = Tab::ALL
            .iter()
            .map(|t| {
                List::new(match t {
                    Tab::Home => Some(Feed::Home),
                    Tab::Subscriptions => Some(Feed::Subscriptions),
                    Tab::WatchLater => Some(Feed::WatchLater),
                    _ => None,
                })
            })
            .collect();
        let mut app = App {
            tab: Tab::Home,
            lists,
            mode: InputMode::Normal,
            query: String::new(),
            query_in_channel: false,
            message: None,
            help: false,
            quit: false,
            look,
            quality,
            quality_cursor: 0,
            log: vec![],
            ticks: 0,
            rest_ticks: 0,
            thumbs_requested: HashSet::new(),
            resolved: HashMap::new(),
            failed: HashMap::new(),
            in_flight: HashSet::new(),
            prefetching: None,
            prefetch_raced: false,
            fetched_details: HashMap::new(),
            details_in_flight: HashSet::new(),
            pending_now: vec![],
            queue_unsaved: false,
            current: queue.current.min(queue_len),
            queue: queue.entries,
            playing: Playing::Nothing,
            queue_waits_for: None,
            quality_restart: None,
            tv_move: None,
            last_sent: None,
            players: vec![],
            active: None,
            next_player: 1,
            queue_cursor: 0,
            saved_tv: tv,
            tv_wait: None,
            tv_list: None,
            tv_cursor: 0,
        };
        let effects = app.ensure_loaded();
        (app, effects)
    }

    // ---- read side, for the UI ------------------------------------------

    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn list_state(&self) -> ListState {
        self.list().state.clone()
    }

    pub fn feed_of(&self, tab: Tab) -> Option<&Feed> {
        self.lists[tab.index()].feed.as_ref()
    }

    /// The current tab's Videos that pass its Filter, in display order.
    pub fn visible(&self) -> Vec<&Video> {
        let l = self.list();
        l.visible.iter().map(|&i| &l.videos[i]).collect()
    }

    /// Index of the selected row: within `visible()`, or within `queue()` on
    /// the Queue tab.
    pub fn cursor(&self) -> usize {
        if self.tab == Tab::Queue { self.queue_cursor } else { self.list().cursor }
    }

    pub fn selected(&self) -> Option<&Video> {
        if self.tab == Tab::Queue { None } else { self.list().selected() }
    }

    pub fn input_mode(&self) -> InputMode {
        self.mode
    }

    /// Text of the Filter (Filter mode, or a kept Filter) or the Search query.
    pub fn input(&self) -> &str {
        match self.mode {
            InputMode::Search => &self.query,
            _ => &self.list().filter,
        }
    }

    pub fn details(&self, id: &str) -> DetailsState {
        if let Some(Ok(d)) = self.fetched_details.get(id) {
            DetailsState::Ready(d.clone())
        } else if let Some((r, _)) = self.resolved.get(id) {
            DetailsState::Ready(r.details.clone())
        } else if self.in_flight.contains(id) || self.details_in_flight.contains(id) {
            DetailsState::Loading
        } else if let Some(e) = self.failed.get(id) {
            DetailsState::Failed(e.clone())
        } else if let Some(Err(e)) = self.fetched_details.get(id) {
            DetailsState::Failed(e.clone())
        } else {
            DetailsState::Unknown
        }
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn active_player(&self) -> Option<PlayerId> {
        self.active
    }

    /// The Active Player is a TV Player.
    pub fn active_is_tv(&self) -> bool {
        self.active.is_some_and(|p| self.is_tv(p))
    }

    /// (position among open Players, count), 1-based, for "player 2/3".
    pub fn player_count(&self) -> (usize, usize) {
        let pos = self
            .active
            .and_then(|a| self.players.iter().position(|p| p.id == a))
            .map(|i| i + 1)
            .unwrap_or(0);
        (pos, self.players.len())
    }

    pub fn now_playing(&self) -> Option<&Status> {
        let a = self.active?;
        self.players.iter().find(|p| p.id == a)?.status.as_ref()
    }

    /// kinetube's Queue, in play order.
    pub fn queue(&self) -> &[QueueEntry] {
        &self.queue
    }

    /// The Queue row whose Video is playing: the row with the ID of the
    /// Video kinetube last sent, while the Queue plays.
    pub fn queue_playing_row(&self) -> Option<usize> {
        self.sent_row().filter(|_| self.queue_waits_for.is_none())
    }

    /// The Queue row of the Video kinetube last sent, while the Queue plays
    /// or waits for the Current entry's Stream.
    fn sent_row(&self) -> Option<usize> {
        if self.playing == Playing::Nothing {
            return None;
        }
        self.queue_row_of(&self.last_sent.as_ref()?.video_id)
    }

    /// The Queue row of the Video with this ID.
    fn queue_row_of(&self, id: &str) -> Option<usize> {
        self.queue.iter().position(|e| e.video.id == id)
    }

    /// The Current entry: the Queue row that plays, or that plays next when
    /// the Queue starts. `None` once the Queue ran past its last row.
    pub fn current_entry(&self) -> Option<usize> {
        (self.current < self.queue.len()).then_some(self.current)
    }

    /// Seconds of the Video at Queue `row` already watched: Now Playing for
    /// the row that plays, its Resume position for the others.
    pub fn queue_played(&self, row: usize) -> Option<f64> {
        if self.queue_playing_row() == Some(row) {
            let sent = self.last_sent.as_ref()?;
            return self.players.iter().find(|p| p.id == sent.player)?.position();
        }
        self.queue.get(row)?.resume
    }

    /// The Queue row whose turn has come but whose Stream is still being
    /// looked up.
    pub fn queue_finding_stream(&self) -> Option<usize> {
        self.queue_waits_for.as_ref().map(|_| self.current)
    }

    /// Number of plays waiting on a Stream lookup.
    pub fn waiting(&self) -> usize {
        self.pending_now.len()
            + usize::from(self.queue_waits_for.is_some())
            + usize::from(self.quality_restart.is_some())
            + usize::from(self.tv_move.is_some())
    }

    pub fn look(&self) -> Look {
        self.look
    }

    pub fn quality(&self) -> Quality {
        self.quality
    }

    /// The highlighted row of the Quality picker, an index into `Quality::ALL`.
    pub fn quality_cursor(&self) -> usize {
        self.quality_cursor
    }

    /// The tallest Watch height of the Video on the Active Player, so the
    /// picker can note Qualities it cannot reach.
    pub fn playing_tops_out(&self) -> Option<u32> {
        let slot = self.players.iter().find(|p| Some(p.id) == self.active)?;
        let loaded = slot.loaded.as_ref()?;
        self.resolved.get(&loaded.video.id)?.0.tallest()
    }

    /// The Rokus in the TV list, `None` while the scan runs.
    pub fn tv_list(&self) -> Option<&[FoundTv]> {
        self.tv_list.as_deref()
    }

    /// The highlighted row of the TV list.
    pub fn tv_cursor(&self) -> usize {
        self.tv_cursor
    }

    /// The TV that TV Players play on.
    pub fn saved_tv(&self) -> Option<&Tv> {
        self.saved_tv.as_ref()
    }

    pub fn log(&self) -> &[LogLine] {
        &self.log
    }

    pub fn help_open(&self) -> bool {
        self.help
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    // ---- write side -----------------------------------------------------

    pub fn update(&mut self, msg: Msg) -> Vec<Effect> {
        let current_before = self.current;
        let mut fx = self.handle(msg);
        // Every change to the Queue or to its Current entry ends with a save.
        if std::mem::take(&mut self.queue_unsaved) || self.current != current_before {
            fx.push(Effect::SaveQueue(SavedQueue { entries: self.queue.clone(), current: self.current }));
        }
        fx
    }

    fn handle(&mut self, msg: Msg) -> Vec<Effect> {
        match msg {
            Msg::Key(k) => {
                self.message = None;
                self.on_key(k)
            }
            Msg::Tick => self.on_tick(),
            Msg::FeedLoaded { feed, result } => self.on_feed(feed, result),
            Msg::Resolved { id, result } => self.on_resolved(id, result),
            Msg::DetailsLoaded { id, result } => {
                self.details_in_flight.remove(&id);
                self.fetched_details.insert(id, result);
                vec![]
            }
            Msg::PlayerStarted { player, result } => {
                if let Err(e) = result {
                    self.message = Some(format!("Player failed to start: {e}"));
                    let mut fx = self.forget_player(player);
                    fx.extend(self.tv_player_failed(player));
                    return fx;
                }
                self.tv_wait.take_if(|w| w.player == Some(player));
                vec![]
            }
            Msg::PlayerStatus { player, result } => match result {
                Ok(s) => {
                    let is_sent = self
                        .last_sent
                        .as_ref()
                        .is_some_and(|l| l.player == player && s.stream.as_ref() == Some(&l.stream));
                    let ended = s.ended && is_sent;
                    if s.stopped && is_sent && !s.ended {
                        self.player_stopped();
                    }
                    if let Some(p) = self.players.iter_mut().find(|p| p.id == player) {
                        p.status = Some(s);
                        p.polling = false;
                    }
                    if ended { self.video_ended() } else { vec![] }
                }
                Err(_) => self.forget_player(player),
            },
            Msg::Log { text, kind } => {
                self.write_log(kind, text);
                vec![]
            }
            Msg::TvsFound(found) => self.on_tvs_found(found),
            Msg::Quit => self.quit(),
        }
    }

    /// Quit. The Queue Video that plays keeps its position, so the next run
    /// resumes it there; `update` then saves the Queue. Players play on.
    fn quit(&mut self) -> Vec<Effect> {
        self.interrupt();
        self.quit = true;
        vec![]
    }

    fn write_log(&mut self, kind: LogKind, text: String) {
        if self.log.len() == LOG_LINES {
            self.log.remove(0);
        }
        self.log.push(LogLine { ticks: self.ticks, text, kind });
    }

    fn list(&self) -> &List {
        &self.lists[self.tab.index()]
    }

    fn list_mut(&mut self) -> &mut List {
        let i = self.tab.index();
        &mut self.lists[i]
    }

    fn on_key(&mut self, key: Key) -> Vec<Effect> {
        if self.help {
            self.help = false;
            return vec![];
        }
        match self.mode {
            InputMode::Normal => self.on_command(key),
            InputMode::Filter => self.on_filter_key(key),
            InputMode::Search => self.on_search_key(key),
            InputMode::ClearQueue => {
                self.mode = InputMode::Normal;
                if key == Key::Char('y') {
                    self.clear_queue();
                    self.message = Some("Queue cleared".into());
                }
                vec![]
            }
            InputMode::Quality => self.on_quality_key(key),
            InputMode::Tvs => self.on_tv_list_key(key),
        }
    }

    fn on_command(&mut self, key: Key) -> Vec<Effect> {
        let queue_tab = self.tab == Tab::Queue;
        match key {
            Key::Char('q') => self.quit(),
            Key::Char('?') => {
                self.help = true;
                vec![]
            }
            Key::Char('Q') => {
                self.mode = InputMode::Quality;
                self.quality_cursor = Quality::ALL.iter().position(|q| *q == self.quality).unwrap_or(0);
                vec![]
            }
            Key::Char('T') => {
                self.look.theme = self.look.theme.next();
                self.message = Some(format!("Theme: {}", self.look.theme.name()));
                vec![Effect::SaveLook(self.look)]
            }
            Key::Char('L') => {
                let had_preview = self.look.layout.shows_preview();
                self.look.layout = self.look.layout.next();
                self.message = Some(format!("Layout: {}", self.look.layout.name()));
                let mut fx = vec![Effect::SaveLook(self.look)];
                if !had_preview {
                    fx.extend(self.request_thumbnail());
                }
                fx
            }
            Key::Char(c @ '1'..='6') => self.switch_tab(Tab::ALL[c as usize - '1' as usize]),
            Key::Tab => self.switch_tab(Tab::ALL[(self.tab.index() + 1) % Tab::ALL.len()]),
            Key::BackTab => {
                let n = Tab::ALL.len();
                self.switch_tab(Tab::ALL[(self.tab.index() + n - 1) % n])
            }
            Key::Char('j') | Key::Down => self.move_cursor(1),
            Key::Char('k') | Key::Up => self.move_cursor(-1),
            Key::PageDown => self.move_cursor(10),
            Key::PageUp => self.move_cursor(-10),
            Key::Char('g') => self.move_cursor(i64::MIN / 2),
            Key::Char('G') => self.move_cursor(i64::MAX / 2),

            // Transport: always the Active Player.
            Key::Char(' ') => self.to_active(Effect::TogglePause),
            Key::Char('n') => self.skip(),
            Key::Left => self.to_active(|p| Effect::Seek(p, -10.0)),
            Key::Right => self.to_active(|p| Effect::Seek(p, 10.0)),
            Key::Char('p') => {
                self.cycle_player();
                vec![]
            }

            // Queue tab rows.
            Key::Enter if queue_tab => self.play_queue_row(self.queue_cursor),
            Key::Char('d') if queue_tab => self.remove_queue_row(self.queue_cursor),
            Key::Char('J') if queue_tab => self.move_queue_row(1),
            Key::Char('K') if queue_tab => self.move_queue_row(-1),
            Key::Char('C') if queue_tab && !self.queue.is_empty() => {
                self.mode = InputMode::ClearQueue;
                vec![]
            }

            Key::Char('/') => {
                self.mode = InputMode::Filter;
                vec![]
            }
            Key::Esc => self.set_filter(String::new()),
            Key::Char('s') => self.start_search(),
            Key::Char('r') => self.reload(),

            // Video actions.
            Key::Enter => self.request_play(Mode::Watch, Target::Active),
            Key::Char('l') if self.active_is_tv() => {
                self.write_log(LogKind::Warn, "Listen plays on this computer only".into());
                vec![]
            }
            Key::Char('l') => self.request_play(Mode::Listen, Target::Active),
            Key::Char('a') => self.add_to_queue(Mode::Watch),
            Key::Char('A') => self.add_to_queue(Mode::Listen),
            Key::Char('P') => self.request_play(Mode::Watch, Target::NewPlayer),
            Key::Char('t') if self.tv_player().is_some() => self.open_tv_list(),
            Key::Char('t') => self.request_play(Mode::Watch, Target::TvPlayer),
            Key::Char('c') => self.open_channel(),
            Key::Char('o') => self.selected_page().map(Effect::OpenUrl).into_iter().collect(),
            Key::Char('y') => {
                let fx: Vec<_> = self.selected_page().map(Effect::CopyText).into_iter().collect();
                if !fx.is_empty() {
                    self.message = Some("Link copied".into());
                }
                fx
            }
            _ => vec![],
        }
    }

    fn selected_page(&self) -> Option<String> {
        self.selected().map(Video::page_url)
    }

    // ---- tabs and Feeds ---------------------------------------------------

    fn switch_tab(&mut self, tab: Tab) -> Vec<Effect> {
        if tab == Tab::Queue && self.tab != Tab::Queue {
            // The Queue tab opens on the Current entry.
            self.queue_cursor = self.current_entry().unwrap_or(self.queue.len().saturating_sub(1));
        }
        self.tab = tab;
        let mut fx = self.ensure_loaded();
        fx.extend(self.selection_changed());
        fx
    }

    /// Request the current tab's Feed if it has one and it was never requested.
    fn ensure_loaded(&mut self) -> Vec<Effect> {
        let l = self.list_mut();
        match (&l.feed, &l.state) {
            (Some(feed), ListState::Empty) => {
                let feed = feed.clone();
                l.state = ListState::Loading;
                vec![Effect::LoadFeed(feed)]
            }
            _ => vec![],
        }
    }

    fn reload(&mut self) -> Vec<Effect> {
        let l = self.list_mut();
        match &l.feed {
            Some(feed) => {
                let feed = feed.clone();
                l.state = ListState::Loading;
                vec![Effect::LoadFeed(feed)]
            }
            None => vec![],
        }
    }

    /// Point `tab` at a new Feed, switch to it and load it.
    fn open_feed(&mut self, tab: Tab, feed: Feed) -> Vec<Effect> {
        self.tab = tab;
        *self.list_mut() = List::new(Some(feed));
        self.rest_ticks = 0;
        self.ensure_loaded()
    }

    fn on_feed(&mut self, feed: Feed, result: Result<Vec<Video>, String>) -> Vec<Effect> {
        let Some(i) = self.lists.iter().position(|l| l.feed.as_ref() == Some(&feed)) else {
            return vec![]; // stale: that tab moved on to another Feed
        };
        let l = &mut self.lists[i];
        match result {
            Ok(videos) => {
                l.videos = videos;
                l.cursor = 0;
                l.visible.clear();
                l.refilter();
                l.state = ListState::Ready;
            }
            Err(e) => l.state = ListState::Failed(e),
        }
        if i == self.tab.index() { self.selection_changed() } else { vec![] }
    }

    fn open_channel(&mut self) -> Vec<Effect> {
        let Some(v) = self.selected() else { return vec![] };
        let from_details = match self.details(&v.id) {
            DetailsState::Ready(d) => Some(d),
            _ => None,
        };
        let url = v
            .channel_url
            .clone()
            .or_else(|| from_details.as_ref().and_then(|d| d.channel_url.clone()));
        let name = v
            .channel
            .clone()
            .or_else(|| from_details.as_ref().and_then(|d| d.channel.clone()))
            .unwrap_or_else(|| "Channel".into());
        match url {
            Some(url) => self.open_feed(Tab::Channel, Feed::Channel { name, url, query: None }),
            None => {
                self.message = Some("This Video's Channel is unknown until its details load".into());
                vec![]
            }
        }
    }

    // ---- Filter and Search --------------------------------------------------

    fn on_filter_key(&mut self, key: Key) -> Vec<Effect> {
        match key {
            Key::Enter => {
                self.mode = InputMode::Normal;
                vec![]
            }
            Key::Esc => {
                self.mode = InputMode::Normal;
                self.set_filter(String::new())
            }
            Key::Backspace => {
                let mut f = self.list().filter.clone();
                f.pop();
                self.set_filter(f)
            }
            Key::Char(c) => {
                let f = format!("{}{c}", self.list().filter);
                self.set_filter(f)
            }
            Key::Down => self.move_cursor(1),
            Key::Up => self.move_cursor(-1),
            _ => vec![],
        }
    }

    fn set_filter(&mut self, filter: String) -> Vec<Effect> {
        let before = self.selected().map(|v| v.id.clone());
        let l = self.list_mut();
        l.filter = filter;
        l.refilter();
        if self.selected().map(|v| v.id.clone()) != before {
            self.selection_changed()
        } else {
            vec![]
        }
    }

    fn start_search(&mut self) -> Vec<Effect> {
        self.query_in_channel =
            self.tab == Tab::Channel && self.lists[Tab::Channel.index()].feed.is_some();
        if !self.query_in_channel {
            self.tab = Tab::Search;
        }
        self.mode = InputMode::Search;
        self.query.clear();
        vec![]
    }

    fn on_search_key(&mut self, key: Key) -> Vec<Effect> {
        match key {
            Key::Esc => {
                self.mode = InputMode::Normal;
                vec![]
            }
            Key::Backspace => {
                self.query.pop();
                vec![]
            }
            Key::Char(c) => {
                self.query.push(c);
                vec![]
            }
            Key::Enter => {
                self.mode = InputMode::Normal;
                let q = self.query.trim().to_string();
                if q.is_empty() {
                    return vec![];
                }
                if self.query_in_channel {
                    if let Some(Feed::Channel { name, url, .. }) =
                        self.lists[Tab::Channel.index()].feed.clone()
                    {
                        return self.open_feed(
                            Tab::Channel,
                            Feed::Channel { name, url, query: Some(q) },
                        );
                    }
                }
                self.open_feed(Tab::Search, Feed::Search(q))
            }
            _ => vec![],
        }
    }

    // ---- cursor, thumbnails, Prefetch -----------------------------------------

    fn move_cursor(&mut self, by: i64) -> Vec<Effect> {
        if self.tab == Tab::Queue {
            let len = self.queue.len() as i64;
            if len > 0 {
                self.queue_cursor =
                    (self.queue_cursor as i64).saturating_add(by).clamp(0, len - 1) as usize;
            }
            return vec![];
        }
        let l = self.list_mut();
        if l.visible.is_empty() {
            return vec![];
        }
        let max = l.visible.len() as i64 - 1;
        let new = (l.cursor as i64).saturating_add(by).clamp(0, max) as usize;
        if new == l.cursor {
            return vec![];
        }
        l.cursor = new;
        self.selection_changed()
    }

    fn selection_changed(&mut self) -> Vec<Effect> {
        self.rest_ticks = 0;
        self.request_thumbnail()
    }

    /// The selected Video's thumbnail, unless the Layout draws none or it
    /// was already requested.
    fn request_thumbnail(&mut self) -> Vec<Effect> {
        if !self.look.layout.shows_preview() {
            return vec![];
        }
        let Some(id) = self.selected().map(|v| v.id.clone()) else { return vec![] };
        if self.thumbs_requested.insert(id.clone()) {
            vec![Effect::FetchThumbnail(id)]
        } else {
            vec![]
        }
    }

    fn on_tick(&mut self) -> Vec<Effect> {
        self.ticks += 1;
        self.rest_ticks += 1;
        let mut fx = vec![];
        if self.rest_ticks >= DETAILS_REST_TICKS {
            if let Some(id) = self.selected().map(|v| v.id.clone()) {
                if !self.fetched_details.contains_key(&id) && self.details_in_flight.insert(id.clone()) {
                    fx.push(Effect::FetchDetails(id));
                }
            }
        }
        if self.rest_ticks >= PREFETCH_REST_TICKS {
            fx.extend(self.cancel_abandoned_prefetch());
            if self.prefetching.is_none() {
                if let Some(id) = self.selected().map(|v| v.id.clone()) {
                    let known = self.resolved.contains_key(&id) || self.failed.contains_key(&id);
                    if !known && self.in_flight.insert(id.clone()) {
                        self.prefetching = Some(id.clone());
                        fx.push(Effect::Prefetch(id));
                    }
                }
            }
        }
        fx.extend(self.prefetch_queue());
        if self.ticks % POLL_EVERY_TICKS == 0 {
            for p in self.players.iter_mut().filter(|p| !p.polling) {
                p.polling = true;
                fx.push(Effect::PollStatus(p.id));
            }
        }
        fx
    }

    /// Prefetch the next Queue entry without a fresh Stream, from the Current
    /// entry downwards and then the rows above it. Only when no lookup
    /// runs: one lookup is ~7 s of CPU, 30 s or more while a Video plays.
    fn prefetch_queue(&mut self) -> Option<Effect> {
        if self.prefetching.is_some() || !self.in_flight.is_empty() || self.queue.is_empty() {
            return None;
        }
        let from = self.current.min(self.queue.len() - 1);
        let rows = (from..self.queue.len()).chain(0..from);
        let id = rows
            .map(|i| &self.queue[i].video.id)
            .find(|id| self.fresh(id).is_none() && !self.failed.contains_key(*id))?
            .clone();
        self.in_flight.insert(id.clone());
        self.prefetching = Some(id.clone());
        Some(Effect::Prefetch(id))
    }

    /// The cursor has rested on another Video, so the running Prefetch is
    /// wasted CPU, unless a play is waiting for it or its Video is in the
    /// Queue. No Video under the cursor (the Queue tab, a Filter with no
    /// matches) is not a new choice.
    fn cancel_abandoned_prefetch(&mut self) -> Option<Effect> {
        let id = self.prefetching.as_ref()?;
        let elsewhere = self.selected().is_some_and(|v| &v.id != id);
        let queued = self.queue_row_of(id).is_some();
        if !elsewhere || queued || self.play_waits_for(id) {
            return None;
        }
        let id = self.prefetching.take()?;
        self.in_flight.remove(&id);
        self.prefetch_raced = false;
        Some(Effect::CancelPrefetch(id))
    }

    fn play_waits_for(&self, id: &str) -> bool {
        self.pending_now.iter().any(|p| p.video.id == id)
            || self.queue_waits_for.as_deref() == Some(id)
            || self.quality_restart.as_ref().is_some_and(|r| r.video_id == id)
            || self.tv_move.as_ref().is_some_and(|m| m.video_id == id)
    }

    fn fresh(&self, id: &str) -> Option<&Resolved> {
        self.resolved
            .get(id)
            .filter(|(_, at)| self.ticks.saturating_sub(*at) <= STREAM_FRESH_TICKS)
            .map(|(r, _)| r)
    }

    // ---- playing -------------------------------------------------------------

    fn request_play(&mut self, mode: Mode, target: Target) -> Vec<Effect> {
        let Some(video) = self.selected().cloned() else { return vec![] };
        let p = Pending { video, mode, target };
        if self.fresh(&p.video.id).is_some() {
            return self.play_now(&p, false, None);
        }
        let id = p.video.id.clone();
        if target == Target::Active {
            self.pending_now.retain(|q| q.target != Target::Active);
        }
        self.pending_now.push(p);
        self.message = Some("Finding stream…".into());
        self.lookup(id)
    }

    /// Look up a Video a play waits for. A running Prefetch of it is at
    /// nice 10, so a normal-priority lookup races it once (ADR 0006); the
    /// runtime sends back one `Msg::Resolved` for both.
    fn lookup(&mut self, id: String) -> Vec<Effect> {
        if self.in_flight.insert(id.clone()) {
            return vec![Effect::Resolve(id)];
        }
        if self.prefetching.as_ref() == Some(&id) && !self.prefetch_raced {
            self.prefetch_raced = true;
            return vec![Effect::Resolve(id)];
        }
        vec![]
    }

    fn on_resolved(&mut self, id: String, result: Result<Resolved, String>) -> Vec<Effect> {
        self.in_flight.remove(&id);
        if self.prefetching.as_deref() == Some(id.as_str()) {
            self.prefetching = None;
            self.prefetch_raced = false;
        }
        let queue_waited = self.queue_waits_for.as_deref() == Some(id.as_str());
        match result {
            Ok(r) => {
                self.failed.remove(&id);
                self.resolved.insert(id.clone(), (r, self.ticks));
            }
            Err(e) => {
                if self.play_waits_for(&id) {
                    self.message = Some(format!("Could not play: {e}"));
                }
                self.failed.insert(id.clone(), e);
                self.pending_now.retain(|p| p.video.id != id);
                if queue_waited {
                    self.queue_waits_for = None;
                    self.playing = Playing::Nothing;
                }
            }
        }
        let restart = self.quality_restart.take_if(|r| r.video_id == id);
        let mut fx = vec![];
        let now: Vec<Pending> = self.pending_now.iter().filter(|p| p.video.id == id).cloned().collect();
        self.pending_now.retain(|p| p.video.id != id);
        for p in now {
            fx.extend(self.play_now(&p, false, None));
        }
        if queue_waited && self.queue_waits_for.is_some() {
            fx.extend(self.play_queue(self.queue_continues()));
        }
        if let Some(r) = restart.filter(|_| self.fresh(&id).is_some()) {
            fx.extend(self.restart_in_quality_on(r.player));
        }
        if let Some(m) = self.tv_move.take_if(|m| m.video_id == id).filter(|_| self.fresh(&id).is_some()) {
            fx.extend(self.move_to_saved_tv(m.player));
        }
        if self.waiting() == 0 && self.message.as_deref() == Some("Finding stream…") {
            self.message = None;
        }
        fx
    }

    /// Play a Video now, as a Queue entry (ADR 0007). A Video not in the
    /// Queue goes in at the Current entry, and the entry that was there
    /// moves down one row. A Video in the Queue plays as its entry where it
    /// stands, from its Resume position. If the Queue was stopped, it stops
    /// again after this Video. `scanned` tells whether the network was
    /// already scanned for the TV this play waits for, and `continues`, set
    /// for a TV play tried again, whether the Queue went on when it was
    /// first tried.
    ///
    /// The interrupted Video keeps its Resume position. If it played on
    /// another Player (`P`, `t`), it stops there, so the Queue plays in one
    /// place only.
    fn play_now(&mut self, p: &Pending, scanned: bool, continues: Option<bool>) -> Vec<Effect> {
        if p.target == Target::TvPlayer && self.tv_player().is_none() && self.saved_tv.is_none() {
            return self.find_tv(p.video.clone(), None, None);
        }
        let continues = continues.unwrap_or_else(|| self.queue_continues());
        let queue_player = self.queue_playing_row().and(self.last_sent.as_ref()).map(|l| l.player);
        // The Video that plays is interrupted only once the new one is sent.
        let stop = self.playing_stop();
        let replays = stop.is_some_and(|(row, _)| self.queue[row].video.id == p.video.id);
        let start = match stop {
            Some((_, at)) if replays => at.resume(),
            _ => self.queue_row_of(&p.video.id).and_then(|i| self.queue[i].resume),
        };
        let mut fx = self.send(&p.video, p.mode, p.target, start);
        if fx.is_empty() {
            return fx;
        }
        self.apply_stop(stop, replays);
        match self.queue_row_of(&p.video.id) {
            Some(i) => self.current = i,
            None => {
                let row = self.current.min(self.queue.len());
                self.queue_mut().insert(row, QueueEntry { video: p.video.clone(), mode: p.mode, resume: None });
                self.current = row;
            }
        }
        self.playing = Playing::Queue { continues };
        self.queue_waits_for = None;
        if let Some(started) = fx.iter().find_map(|e| match e {
            Effect::StartTvPlayer { player, .. } => Some(*player),
            _ => None,
        }) {
            self.tv_wait =
                Some(TvWait { video: p.video.clone(), player: Some(started), scanned, prefer: None, continues: Some(continues) });
        }
        if let Some(old) = queue_player.filter(|old| Some(*old) != self.active) {
            fx.insert(0, Effect::Stop(old));
        }
        fx
    }

    /// Send a Video with a fresh Stream to a Player, starting at `start`
    /// seconds if given.
    fn send(&mut self, video: &Video, mode: Mode, target: Target, start: Option<f64>) -> Vec<Effect> {
        let to = match target {
            Target::Active => self.active,
            Target::NewPlayer => None,
            Target::TvPlayer => self.tv_player(),
        };
        let on_tv = target == Target::TvPlayer || to.is_some_and(|p| self.is_tv(p));
        let mode = if on_tv && mode == Mode::Listen {
            self.write_log(LogKind::Warn, format!("“{}” plays in Watch: Listen plays on this computer only", video.title));
            Mode::Watch
        } else {
            mode
        };
        let Some(stream) = self.fresh(&video.id).and_then(|r| r.stream(mode, self.quality)) else {
            self.message = Some(format!("“{}” has no playable stream", video.title));
            return vec![];
        };
        let play = Play { stream: stream.to_string(), title: video.title.clone(), mode, start };
        let (player, fx) = match (to, target) {
            (Some(player), _) => (player, Effect::Load { player, play: play.clone() }),
            (None, Target::TvPlayer) => {
                let Some(tv) = self.saved_tv.clone() else { return vec![] };
                let player = self.new_player(true);
                (player, Effect::StartTvPlayer { player, tv, play: play.clone() })
            }
            (None, _) => {
                let player = self.new_player(false);
                (player, Effect::StartPlayer { player, play: play.clone() })
            }
        };
        self.active = Some(player);
        self.last_sent = Some(SentStream { player, stream: play.stream.clone(), video_id: video.id.clone() });
        if let Some(slot) = self.players.iter_mut().find(|p| p.id == player) {
            slot.loaded = Some(Loaded { video: video.clone(), play });
        }
        vec![fx]
    }

    // ---- Quality ------------------------------------------------------------

    fn on_quality_key(&mut self, key: Key) -> Vec<Effect> {
        match picker_key(&mut self.quality_cursor, Quality::ALL.len(), key) {
            PickerKey::Close => self.mode = InputMode::Normal,
            PickerKey::Pick => {
                self.mode = InputMode::Normal;
                self.quality = Quality::ALL[self.quality_cursor];
                self.message = Some(format!("Quality: {}", self.quality.name()));
                let mut fx = vec![Effect::SaveQuality(self.quality)];
                fx.extend(self.restart_in_quality());
                return fx;
            }
            _ => {}
        }
        vec![]
    }

    /// The Watch Video on the Active Player starts again where it is, in
    /// the Stream for the current Quality. Other Players pick the Quality up
    /// with their next Video.
    fn restart_in_quality(&mut self) -> Vec<Effect> {
        match self.active {
            Some(player) => self.restart_in_quality_on(player),
            None => vec![],
        }
    }

    /// Restart `player`'s Watch Video where it is, in the current Quality.
    /// A Stream too old to play is looked up first, and the restart happens
    /// when it arrives, at the position the Video has reached by then.
    fn restart_in_quality_on(&mut self, player: PlayerId) -> Vec<Effect> {
        let Some(slot) = self.players.iter().find(|p| p.id == player) else { return vec![] };
        let Some(Loaded { video, play: Play { mode: Mode::Watch, stream: old, .. } }) = slot.loaded.clone() else {
            return vec![];
        };
        if slot.loaded_ended() {
            return vec![];
        }
        let position = slot.position();
        let Some(fresh) = self.fresh(&video.id) else {
            self.quality_restart = Some(QualityRestart { player, video_id: video.id.clone() });
            self.message = Some("Finding stream…".into());
            return self.lookup(video.id);
        };
        let Some(stream) = fresh.stream(Mode::Watch, self.quality) else { return vec![] };
        if stream == old {
            return vec![];
        }
        let play = Play { stream: stream.to_string(), title: video.title.clone(), mode: Mode::Watch, start: position };
        if let Some(sent) = self.last_sent.as_mut().filter(|l| l.player == player) {
            sent.stream = play.stream.clone();
        }
        if let Some(slot) = self.players.iter_mut().find(|p| p.id == player) {
            slot.loaded = Some(Loaded { video, play: play.clone() });
        }
        vec![Effect::Load { player, play }]
    }

    // ---- the Queue ----------------------------------------------------------

    /// The Queue goes on after the Video that plays.
    fn queue_continues(&self) -> bool {
        self.playing == Playing::Queue { continues: true }
    }

    /// Add the selected Video to the Queue, unless it is already there.
    /// When nothing plays, this starts the Queue at the Current entry. If
    /// the Queue was to stop after the Video that plays, it continues instead.
    fn add_to_queue(&mut self, mode: Mode) -> Vec<Effect> {
        let Some(video) = self.selected().cloned() else { return vec![] };
        if self.queue_row_of(&video.id).is_some() {
            self.message = Some("Already in the Queue".into());
            return vec![];
        }
        self.message = Some(format!("Added to the Queue: {}", video.title));
        self.queue_mut().push(QueueEntry { video, mode, resume: None });
        if self.queue_continues() {
            return vec![];
        }
        // A Queue that ran out stopped past its last row: it starts, or
        // goes on, at the Video just added.
        self.current = self.current.min(self.queue.len() - 1);
        match self.playing {
            Playing::Nothing => self.play_queue(true),
            _ => {
                self.playing = Playing::Queue { continues: true };
                vec![]
            }
        }
    }

    /// Enter on Queue row `row`: it becomes the Current entry where it
    /// stands, and plays. If the Queue was stopped, it stops again after
    /// this Video, unless a Video is added meanwhile. Enter on the row that
    /// plays is no interruption: the Video starts again where it is, or
    /// from the beginning within its last 30 seconds.
    fn play_queue_row(&mut self, row: usize) -> Vec<Effect> {
        let Some(id) = self.queue.get(row).map(|e| e.video.id.clone()) else { return vec![] };
        let continues = self.queue_continues();
        let stop = self.playing_stop();
        // The interrupted Video may leave the Queue, which moves the rows
        // below it up one.
        self.apply_stop(stop, self.queue_playing_row() == Some(row));
        if let Some(row) = self.queue_row_of(&id) {
            self.current = row;
        }
        self.play_queue(continues)
    }

    /// Play the Current entry on the Active Player, with a fresh Stream.
    /// Looks the Stream up first if it is missing or old. Past the last row
    /// the Queue stops; it does not wrap to the top. After this Video, the
    /// Queue goes on if `continues`.
    fn play_queue(&mut self, continues: bool) -> Vec<Effect> {
        let Some(QueueEntry { video, mode, resume }) = self.queue.get(self.current).cloned() else {
            self.playing = Playing::Nothing;
            self.queue_waits_for = None;
            return vec![];
        };
        self.playing = Playing::Queue { continues };
        if self.fresh(&video.id).is_none() {
            self.queue_waits_for = Some(video.id.clone());
            return self.lookup(video.id);
        }
        self.queue_waits_for = None;
        let fx = self.send(&video, mode, Target::Active, resume);
        if fx.is_empty() {
            self.playing = Playing::Nothing;
        }
        fx
    }

    /// Where the Queue Video that plays stops if it stops now: its row, and
    /// the last Now Playing position seen for it. A stop within its last 30
    /// seconds counts as its end (ADR 0007). A Video of unknown length
    /// never counts as ended. `None` when nothing in the Queue plays or its
    /// position is unknown.
    fn playing_stop(&self) -> Option<(usize, StopAt)> {
        let row = self.queue_playing_row()?;
        let sent = self.last_sent.as_ref()?;
        let status = self
            .players
            .iter()
            .find(|p| p.id == sent.player)
            .and_then(|p| p.status.as_ref())
            .filter(|s| s.stream.as_ref() == Some(&sent.stream) && !s.ended)?;
        let pos = status.position?;
        let length = status.duration.or(self.queue[row].video.duration.map(|d| d as f64));
        if length.is_some_and(|len| pos >= len - END_WINDOW_SECS) {
            return Some((row, StopAt::End));
        }
        Some((row, StopAt::At(pos)))
    }

    /// The Queue Video that plays is interrupted. Its entry keeps the
    /// position it stopped at as its Resume position, or leaves the Queue if
    /// it stopped within its last 30 seconds; then the next row becomes the
    /// Current entry. Returns whether the entry left.
    fn interrupt(&mut self) -> bool {
        let stop = self.playing_stop();
        self.apply_stop(stop, false)
    }

    /// Apply a `playing_stop` taken earlier. When the same Video plays again
    /// right away (`replays`), its entry always stays: within its last 30
    /// seconds it starts again from the beginning, as an end screen helps
    /// nobody. Returns whether the entry left.
    fn apply_stop(&mut self, stop: Option<(usize, StopAt)>, replays: bool) -> bool {
        match stop {
            Some((row, StopAt::End)) if !replays => {
                self.remove_row(row);
                true
            }
            Some((row, at)) => {
                self.queue_mut()[row].resume = at.resume();
                false
            }
            None => false,
        }
    }

    /// The Video kinetube sent ended. Its entry leaves the Queue. Then the
    /// Current entry plays if the Queue continues. A Video that played on
    /// while the Current entry's Stream is looked up leaves the Queue too,
    /// and the Current entry plays once its Stream arrives.
    fn video_ended(&mut self) -> Vec<Effect> {
        if self.queue_waits_for.is_some() {
            if let Some(row) = self.sent_row().filter(|&row| row != self.current) {
                self.remove_row(row);
            }
            return vec![];
        }
        if let Some(row) = self.queue_playing_row() {
            self.remove_row(row);
        }
        self.queue_goes_on()
    }

    /// The Video that played had its turn. The Current entry plays if the
    /// Queue continues; otherwise nothing plays.
    fn queue_goes_on(&mut self) -> Vec<Effect> {
        let Playing::Queue { continues } = self.playing else { return vec![] };
        if continues {
            return self.play_queue(true);
        }
        self.playing = Playing::Nothing;
        self.last_sent = None;
        vec![]
    }

    /// `n` (ADR 0007). The skipped entry stays in its row with its Resume
    /// position, and the next row becomes the Current entry and plays if
    /// the Queue continues. If nothing plays next, the Player stops.
    fn skip(&mut self) -> Vec<Effect> {
        let player = self.last_sent.as_ref().map(|l| l.player);
        if let Some(row) = self.queue_playing_row() {
            // After `d` and then `a` of the Video that plays, its row is not
            // the Current entry, which then already is the next row.
            let at_current = row == self.current;
            if !self.interrupt() && at_current {
                self.current += 1;
            }
        }
        let fx = self.queue_goes_on();
        match (fx.is_empty(), player, self.playing) {
            (true, Some(p), Playing::Nothing) => vec![Effect::Stop(p)],
            _ => fx,
        }
    }

    /// `d`. Removing the Current entry makes the next row the Current
    /// entry. If its Video plays, it plays on, and the Queue goes on after
    /// it as before. If it waited for its Stream, the next row plays now.
    fn remove_queue_row(&mut self, i: usize) -> Vec<Effect> {
        if i >= self.queue.len() {
            return vec![];
        }
        let current_waited = i == self.current && self.queue_waits_for.is_some();
        self.remove_row(i);
        if current_waited {
            self.queue_waits_for = None;
            return self.play_queue(self.queue_continues());
        }
        vec![]
    }

    /// `J` and `K`. Move the row under the cursor one row down or up. The
    /// cursor follows the row, and the Current entry stays with its Video.
    fn move_queue_row(&mut self, by: i64) -> Vec<Effect> {
        let from = self.queue_cursor;
        let to = from as i64 + by;
        if from >= self.queue.len() || to < 0 || to >= self.queue.len() as i64 {
            return vec![];
        }
        let to = to as usize;
        self.queue_mut().swap(from, to);
        if self.current == from {
            self.current = to;
        } else if self.current == to {
            self.current = from;
        }
        self.queue_cursor = to;
        vec![]
    }

    /// Remove Queue row `i`. The Current entry stays with its Video, or
    /// moves to the next row when `i` is the Current entry.
    fn remove_row(&mut self, i: usize) {
        self.queue_mut().remove(i);
        if i < self.current {
            self.current -= 1;
        }
        self.clamp_queue_cursor();
    }

    /// Empty the Queue. A Video it is playing plays on, and then the
    /// Player stops.
    fn clear_queue(&mut self) {
        self.queue_mut().clear();
        self.current = 0;
        self.queue_cursor = 0;
        self.playing = match self.playing {
            Playing::Queue { .. } if self.queue_waits_for.take().is_none() => Playing::Queue { continues: false },
            _ => Playing::Nothing,
        };
    }

    /// Every change to the Queue's rows goes through here, so each one is
    /// saved. `update` saves a change of the Current entry too.
    fn queue_mut(&mut self) -> &mut Vec<QueueEntry> {
        self.queue_unsaved = true;
        &mut self.queue
    }

    fn clamp_queue_cursor(&mut self) {
        self.queue_cursor = self.queue_cursor.min(self.queue.len().saturating_sub(1));
    }

    // ---- Players ------------------------------------------------------------

    /// A new Player, which becomes the Active Player.
    fn new_player(&mut self, is_tv: bool) -> PlayerId {
        let player = PlayerId(self.next_player);
        self.next_player += 1;
        self.players.push(PlayerSlot { id: player, status: None, polling: false, loaded: None, is_tv });
        self.active = Some(player);
        player
    }

    fn is_tv(&self, player: PlayerId) -> bool {
        self.players.iter().any(|p| p.id == player && p.is_tv)
    }

    /// The running TV Player.
    fn tv_player(&self) -> Option<PlayerId> {
        self.players.iter().find(|p| p.is_tv).map(|p| p.id)
    }

    /// The Player kinetube sent a Video to stopped before its end, and stays
    /// open: the TV's kinetube app exited. The Queue is kept, with the
    /// position the Video reached, and nothing plays next.
    fn player_stopped(&mut self) {
        self.interrupt();
        self.last_sent = None;
        self.playing = Playing::Nothing;
        self.queue_waits_for = None;
    }

    // ---- the TV ---------------------------------------------------------------

    /// Scan the network for a TV, then play `video` on it.
    fn find_tv(&mut self, video: Video, prefer: Option<String>, continues: Option<bool>) -> Vec<Effect> {
        self.tv_wait = Some(TvWait { video, player: None, scanned: true, prefer, continues });
        self.message = Some("Looking for the TV…".into());
        vec![Effect::FindTvs]
    }

    /// A scan finished. A TV play waiting for it goes to the first Roku with
    /// the kinetube app (the one it had before, if that one answered), and
    /// that TV is saved.
    fn on_tvs_found(&mut self, found: Vec<FoundTv>) -> Vec<Effect> {
        if self.mode == InputMode::Tvs && self.tv_list.is_none() {
            self.fill_tv_list(found);
            return vec![];
        }
        if !self.tv_wait.as_ref().is_some_and(|w| w.player.is_none()) {
            return vec![];
        }
        let Some(wait) = self.tv_wait.take() else { return vec![] };
        if self.message.as_deref() == Some("Looking for the TV…") {
            self.message = None;
        }
        let with_app = || found.iter().filter(|f| f.has_app());
        let pick = with_app()
            .find(|f| wait.prefer.as_ref() == Some(&f.tv.serial))
            .or_else(|| with_app().next());
        let Some(pick) = pick else {
            let without: Vec<String> =
                found.iter().map(|f| format!("{}: {}", f.name, f.app.label())).collect();
            let mut text = "No Roku with the kinetube app answered".to_string();
            if !without.is_empty() {
                text.push_str(&format!(" ({})", without.join(", ")));
            }
            self.message = Some(text.clone());
            self.write_log(LogKind::Err, text);
            return vec![];
        };
        let tv = pick.tv.clone();
        self.write_log(LogKind::Ok, format!("TV: {} at {}", pick.name, tv.address));
        self.saved_tv = Some(tv.clone());
        let mut fx = vec![Effect::SaveTv(tv)];
        fx.extend(self.play_now(&Pending { video: wait.video, mode: Mode::Watch, target: Target::TvPlayer }, true, wait.continues));
        fx
    }

    /// A TV Player failed to start. If its TV did not answer and the
    /// network was not scanned for this play yet, scan and try again.
    fn tv_player_failed(&mut self, player: PlayerId) -> Vec<Effect> {
        let Some(wait) = self.tv_wait.take_if(|w| w.player == Some(player)) else { return vec![] };
        if wait.scanned {
            return vec![];
        }
        let prefer = self.saved_tv.take().map(|tv| tv.serial);
        self.find_tv(wait.video, prefer, wait.continues)
    }

    // ---- the TV list -----------------------------------------------------------

    /// `t` while a TV Player runs: scan for Rokus to switch to.
    fn open_tv_list(&mut self) -> Vec<Effect> {
        self.mode = InputMode::Tvs;
        self.tv_list = None;
        self.tv_cursor = 0;
        vec![Effect::FindTvs]
    }

    /// The cursor starts on the TV that plays now, else on the first Roku
    /// that can be picked.
    fn fill_tv_list(&mut self, found: Vec<FoundTv>) {
        let now = self.saved_tv.as_ref().map(|tv| &tv.serial);
        self.tv_cursor = found
            .iter()
            .position(|f| Some(&f.tv.serial) == now)
            .or_else(|| found.iter().position(|f| f.has_app()))
            .unwrap_or(0);
        self.tv_list = Some(found);
    }

    fn on_tv_list_key(&mut self, key: Key) -> Vec<Effect> {
        let rows = self.tv_list.as_ref().map_or(0, Vec::len);
        match picker_key(&mut self.tv_cursor, rows, key) {
            PickerKey::Close => self.mode = InputMode::Normal,
            PickerKey::Pick => {
                let Some(pick) = self.tv_list.as_ref().and_then(|l| l.get(self.tv_cursor)) else {
                    return vec![];
                };
                if !pick.has_app() {
                    self.message = Some(format!("{}: {}", pick.name, pick.app.label()));
                    return vec![];
                }
                let (name, tv) = (pick.name.clone(), pick.tv.clone());
                self.mode = InputMode::Normal;
                return self.switch_tv(name, tv);
            }
            _ => {}
        }
        vec![]
    }

    /// Make `tv` the TV and save it. The TV Player there replaces the old
    /// one, and the Video the old one played continues at its position.
    fn switch_tv(&mut self, name: String, tv: Tv) -> Vec<Effect> {
        if self.saved_tv.as_ref().is_some_and(|now| now.serial == tv.serial) {
            return vec![];
        }
        self.write_log(LogKind::Ok, format!("TV: {name} at {}", tv.address));
        self.saved_tv = Some(tv.clone());
        let mut fx = vec![Effect::SaveTv(tv)];
        if let Some(old) = self.tv_player() {
            fx.extend(self.move_to_saved_tv(old));
        }
        fx
    }

    /// A new TV Player on the saved TV takes over from the TV Player `old`
    /// and continues its Video at the position it has reached. The Queue,
    /// if that Video is the Queue's, goes on there. An old Stream is looked
    /// up first, and `old` plays on until it arrives.
    fn move_to_saved_tv(&mut self, old: PlayerId) -> Vec<Effect> {
        let Some(slot) = self.players.iter().find(|p| p.id == old) else { return vec![] };
        let (video, start) = (slot.loaded.as_ref().filter(|_| !slot.loaded_ended()).map(|l| l.video.clone()), slot.position());
        let Some(video) = video else { return self.retire_tv_player(old) };
        let Some(fresh) = self.fresh(&video.id) else {
            self.tv_move = Some(TvMove { player: old, video_id: video.id.clone() });
            self.message = Some("Finding stream…".into());
            return self.lookup(video.id);
        };
        if fresh.stream(Mode::Watch, self.quality).is_none() {
            self.message = Some(format!("“{}” has no playable stream", video.title));
            return vec![];
        }
        let sent_elsewhere = self.last_sent.clone().filter(|l| l.player != old);
        let mut fx = self.retire_tv_player(old);
        let started = self.send(&video, Mode::Watch, Target::TvPlayer, start);
        if sent_elsewhere.is_some() {
            self.last_sent = sent_elsewhere;
        }
        if let Some(Effect::StartTvPlayer { player, .. }) = started.first() {
            self.tv_wait = Some(TvWait { video, player: Some(*player), scanned: true, prefer: None, continues: None });
        }
        fx.extend(started);
        fx
    }

    /// Stop the TV Player `old` and forget it.
    fn retire_tv_player(&mut self, old: PlayerId) -> Vec<Effect> {
        self.players.retain(|p| p.id != old);
        if self.active == Some(old) {
            self.active = self.players.last().map(|p| p.id);
        }
        self.tv_wait = None;
        vec![Effect::Stop(old), Effect::ForgetPlayer(old)]
    }

    fn to_active(&self, f: impl FnOnce(PlayerId) -> Effect) -> Vec<Effect> {
        self.active.map(f).into_iter().collect()
    }

    fn cycle_player(&mut self) {
        if self.players.is_empty() {
            return;
        }
        let i = self
            .active
            .and_then(|a| self.players.iter().position(|p| p.id == a))
            .map(|i| (i + 1) % self.players.len())
            .unwrap_or(0);
        self.active = Some(self.players[i].id);
    }

    /// A closed Player takes nothing with it: the Queue stays, and the next
    /// start of the Queue plays its Current entry. The runtime lets go of it
    /// too.
    fn forget_player(&mut self, player: PlayerId) -> Vec<Effect> {
        if self.last_sent.as_ref().is_some_and(|l| l.player == player) {
            self.interrupt();
        }
        self.players.retain(|p| p.id != player);
        if self.active == Some(player) {
            self.active = self.players.last().map(|p| p.id);
        }
        if self.last_sent.as_ref().is_some_and(|l| l.player == player) {
            self.last_sent = None;
            self.playing = Playing::Nothing;
        }
        vec![Effect::ForgetPlayer(player)]
    }
}
