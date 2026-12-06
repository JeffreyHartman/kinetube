//! Runtime: terminal, event loop, and the I/O behind each `Effect`.
//! Behavior lives in `app.rs`; this file only performs effects and feeds
//! results back as `Msg`s.

use anyhow::Result;
use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use futures::StreamExt;
use kinetube::thumbs::Thumbnail;
use ratatui_image::picker::Picker;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;
use tokio::sync::{Semaphore, mpsc, oneshot};
use kinetube::app::{App, Effect, Key, LogKind, Msg, PlayerId, Saved, TICK_MS};
use kinetube::look::Look;
use kinetube::saved;
use kinetube::domain::{Play, QueueEntry, Tv};
use kinetube::tv::TvPlayer;
use kinetube::player::{self, Backend, Ipc, Status};
use kinetube::ui::{self, View};
use kinetube::ytdlp::{Priority, YtDlp};

struct Runtime {
    tx: mpsc::UnboundedSender<Msg>,
    thumb_tx: mpsc::UnboundedSender<(String, Thumbnail)>,
    picker: Picker,
    ytdlp: Arc<YtDlp>,
    backend: Arc<Backend>,
    /// yt-dlp lookups are CPU-heavy (~7 s of CPU each on a dual-core Intel laptop).
    resolve_slots: Arc<Semaphore>,
    /// The running Prefetch. Aborting its task drops its lookup: the helper
    /// gets a cancel and kills its child, or `kill_on_drop` kills the folder
    /// build. A play that waits for it sends on `race` (see `RunningPrefetch`).
    prefetch: Option<RunningPrefetch>,
    /// Each Player's task, which runs the commands sent here in order.
    players: HashMap<PlayerId, mpsc::UnboundedSender<Effect>>,
}

struct RunningPrefetch {
    id: String,
    task: tokio::task::AbortHandle,
    /// Starts a normal-priority lookup racing the Prefetch, in its task.
    /// Taken by the first play that waits for it.
    race: Option<oneshot::Sender<()>>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let ytdlp = Arc::new(YtDlp::from_env());
    let backend = Arc::new(Backend::detect());

    let _ = std::fs::create_dir_all(log_path().parent().unwrap());
    let _ = std::fs::write(log_path(), "");
    log(&format!("kinetube started, backend {backend:?}"));
    let mut terminal = ratatui::init();
    let picker = kinetube::thumbs::picker();
    log(&format!("images: {:?}", picker.protocol_type()));
    let result = run(&mut terminal, picker, ytdlp, backend).await;
    ratatui::restore();
    result
}

/// A draw this slow holds up keys enough to notice, so it goes in the log.
const SLOW_DRAW: Duration = Duration::from_millis(50);

async fn run(
    terminal: &mut ratatui::DefaultTerminal,
    picker: Picker,
    ytdlp: Arc<YtDlp>,
    backend: Arc<Backend>,
) -> Result<()> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();
    let (thumb_tx, mut thumb_rx) = mpsc::unbounded_channel::<(String, Thumbnail)>();
    let mut rt = Runtime {
        tx: tx.clone(),
        thumb_tx,
        picker: picker.clone(),
        ytdlp,
        backend,
        resolve_slots: Arc::new(Semaphore::new(2)),
        prefetch: None,
        players: HashMap::new(),
    };
    let font = picker.font_size();
    let cell_aspect = font.height as f32 / font.width.max(1) as f32;
    let mut view = View { thumbs: HashMap::new(), frame: 0, cell_aspect };

    let (mut app, effects) = App::with_saved(Saved {
        look: load_look(),
        queue: load_queue(),
        quality: saved::parse_quality(&read_state("quality")),
        tv: saved::parse_tv(&read_state("tv")),
    });
    let player_name = match *rt.backend {
        Backend::Iina(_) => "IINA",
        Backend::Mpv => "mpv",
    };
    report(&tx, LogKind::Info, format!("kinetube started, Players open in {player_name}"));
    report(&tx, LogKind::Info, format!("images: {:?}", picker.protocol_type()));
    tokio::spawn({
        let (y, tx) = (rt.ytdlp.clone(), tx.clone());
        let started = std::time::Instant::now();
        async move {
            let secs = || started.elapsed().as_secs_f32();
            match y.start_helper().await {
                Ok(v) => report(&tx, LogKind::Info, format!("lookup helper ready in {:.1}s, yt-dlp {v}", secs())),
                Err(why) => report(&tx, LogKind::Warn, format!("lookup helper unavailable, lookups use yt-dlp: {why}")),
            }
            // Cookie reads go to the debug log file only, unless one fails.
            let Some(mut notes) = y.helper_notes().await else { return };
            while let Some(note) = notes.recv().await {
                if note.warn {
                    report(&tx, LogKind::Warn, note.text);
                } else {
                    log(&note.text);
                }
            }
        }
    });
    for e in effects {
        rt.perform(e);
    }

    let mut keys = EventStream::new();
    let mut ticker = tokio::time::interval(Duration::from_millis(TICK_MS));

    // Redraw after anything happens, and on every 5th tick for Now Playing
    // and spinners. Drawing 10×/s kept iTerm2 busy for nothing.
    let mut dirty = true;
    let mut drawn_look = app.look();
    loop {
        if dirty {
            // An iTerm2 thumbnail stays on screen until something is drawn
            // over it, and a new Look moves every panel. Not
            // `terminal.clear()`: it asks the terminal for the cursor
            // position, and `keys` takes the answer first, so it times out.
            if app.look() != drawn_look {
                drawn_look = app.look();
                use crossterm::terminal::{Clear, ClearType};
                crossterm::execute!(std::io::stdout(), Clear(ClearType::All))?;
                // Forget the last frame, so the next draw writes every cell.
                terminal.swap_buffers();
            }
            let started = std::time::Instant::now();
            terminal.draw(|f| ui::draw(f, &app, &mut view))?;
            let took = started.elapsed();
            if took >= SLOW_DRAW {
                log(&format!("slow draw: {} ms", took.as_millis()));
            }
            dirty = false;
        }
        let first = tokio::select! {
            Some(Ok(ev)) = keys.next() => Input::from(ev),
            _ = ticker.tick() => {
                view.frame += 1;
                dirty |= view.frame % 5 == 0;
                Input::Msg(Msg::Tick)
            }
            Some(m) = rx.recv() => Input::Msg(m),
            Some(t) = thumb_rx.recv() => Input::Thumbnail(t),
        };
        // Take everything else already waiting before the next draw. Held
        // arrow keys then cost one draw per batch, not one per key.
        let mut inputs = vec![first];
        // poll!, not now_or_never: crossterm keeps the first waker it is
        // given until a key arrives, and now_or_never's waker wakes nothing.
        // Keys would then wait for the next Tick.
        while let Poll::Ready(Some(Ok(ev))) = futures::poll!(keys.next()) {
            inputs.push(Input::from(ev));
        }
        inputs.extend(std::iter::from_fn(|| rx.try_recv().ok()).map(Input::Msg));
        inputs.extend(std::iter::from_fn(|| thumb_rx.try_recv().ok()).map(Input::Thumbnail));
        for input in inputs {
            match input {
                Input::Msg(msg) => {
                    dirty |= msg != Msg::Tick;
                    if let Msg::Resolved { id, .. } = &msg {
                        rt.prefetch.take_if(|p| &p.id == id);
                    }
                    for e in app.update(msg) {
                        rt.perform(e);
                    }
                    // Saves are written synchronously in `perform`, so the
                    // Queue saved on quit is on disk before this returns.
                    if app.should_quit() {
                        return Ok(());
                    }
                }
                Input::Thumbnail((id, thumb)) => {
                    view.thumbs.insert(id, thumb);
                    dirty = true;
                }
                Input::Redraw => dirty = true,
                Input::Ignore => {}
            }
        }
    }
}

/// One thing that happened, in the order the loop handles them.
enum Input {
    Msg(Msg),
    Thumbnail((String, Thumbnail)),
    Redraw,
    Ignore,
}

impl From<Event> for Input {
    fn from(ev: Event) -> Self {
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
                    // Through the app, so the Queue is saved first.
                    return Input::Msg(Msg::Quit);
                }
                map_key(k).map_or(Input::Ignore, |key| Input::Msg(Msg::Key(key)))
            }
            Event::Resize(..) => Input::Redraw,
            _ => Input::Ignore,
        }
    }
}


fn map_key(k: KeyEvent) -> Option<Key> {
    Some(match k.code {
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        _ => return None,
    })
}

fn socket_path(player: PlayerId) -> PathBuf {
    // /tmp, not $TMPDIR: macOS's $TMPDIR is long and Unix socket paths are
    // limited to ~104 bytes.
    PathBuf::from(format!("/tmp/kine-{}-{}.sock", std::process::id(), player.0))
}

impl Runtime {
    /// Run one Stream lookup in a task that sends back one `Msg::Resolved`.
    /// A Prefetch (`race` given) can be raced by a normal-priority lookup
    /// when a play waits for it: the race lookup does not wait for a slot,
    /// as the Prefetch holds one, and the first answer wins (`YtDlp::race`).
    fn spawn_resolve(&self, id: String, race: Option<oneshot::Receiver<()>>) -> tokio::task::JoinHandle<()> {
        let (y, slots, tx) = (self.ytdlp.clone(), self.resolve_slots.clone(), self.tx.clone());
        tokio::spawn(async move {
            let prefetch = race.is_some();
            let what = if prefetch { "prefetch" } else { "resolve" };
            let priority = if prefetch { Priority::Low } else { Priority::Normal };
            let mut started = std::time::Instant::now();
            let lookup = async {
                let _permit = slots.acquire().await;
                report(&tx, LogKind::Info, format!("{what} {id}: lookup"));
                y.look_up(&id, priority).await
            };
            let mut lookup = std::pin::pin!(lookup);
            let (outcome, raced) = match race {
                None => (lookup.await, false),
                Some(race) => tokio::select! {
                    o = &mut lookup => (o, false),
                    Ok(()) = race => {
                        let ran = started.elapsed().as_secs_f32();
                        report(&tx, LogKind::Info, format!(
                            "resolve {id}: play lookup races the prefetch, which has run {ran:.1}s"
                        ));
                        started = std::time::Instant::now();
                        (y.race(&id, lookup).await, true)
                    }
                },
            };
            if let Some(why) = &outcome.fallback {
                report(&tx, LogKind::Warn, format!("lookup helper unavailable, lookups use yt-dlp: {why}"));
            }
            let via = outcome.via;
            let result = outcome.result.map_err(|e| e.to_string());
            let secs = started.elapsed().as_secs_f32();
            let what = if raced { "race" } else { what };
            let won = match (raced, outcome.priority) {
                (false, _) => "",
                (true, Priority::Normal) => ", play lookup won, prefetch cancelled",
                (true, Priority::Low) => ", prefetch won, play lookup cancelled",
            };
            match &result {
                Ok(_) => report(&tx, LogKind::Ok, format!("{what} {id}: {via} ok in {secs:.1}s{won}")),
                Err(e) => report(&tx, LogKind::Err, format!("{what} {id}: {via} failed in {secs:.1}s{won}: {e}")),
            }
            let _ = tx.send(Msg::Resolved { id: id.clone(), result });
        })
    }

    /// Start a Player's task; its commands go through `self.players`.
    fn spawn_player(&mut self, player: PlayerId, launch: Launch, play: Play) {
        let (ptx, prx) = mpsc::unbounded_channel();
        self.players.insert(player, ptx);
        tokio::spawn(player_task(player, launch, play, prx, self.tx.clone()));
    }

    fn perform(&mut self, effect: Effect) {
        match &effect {
            Effect::PollStatus(_) | Effect::FetchThumbnail(_) | Effect::FetchDetails(_) => {}
            Effect::SaveQueue(q) => log(&format!("effect SaveQueue ({} entries)", q.len())),
            _ => log(&format!("effect {effect:?}")),
        }
        let tx = self.tx.clone();
        match effect {
            Effect::LoadFeed(feed) => {
                let y = self.ytdlp.clone();
                tokio::spawn(async move {
                    let started = std::time::Instant::now();
                    report(&tx, LogKind::Info, format!("feed {}: yt-dlp lookup", feed.label()));
                    let result = y.feed(&feed).await.map_err(|e| e.to_string());
                    let secs = started.elapsed().as_secs_f32();
                    match &result {
                        Ok(v) => report(&tx, LogKind::Ok, format!("feed {}: {} videos in {secs:.1}s", feed.label(), v.len())),
                        Err(e) => report(&tx, LogKind::Err, format!("feed {}: {e}", feed.label())),
                    }
                    let _ = tx.send(Msg::FeedLoaded { feed, result });
                });
            }
            Effect::Resolve(id) => {
                // A play waits for the running Prefetch of this Video: race
                // it in its task, which sends the one `Msg::Resolved`. If
                // that task has just ended, its answer is on its way.
                match self.prefetch.as_mut().filter(|p| p.id == id) {
                    Some(p) => {
                        if let Some(race) = p.race.take() {
                            let _ = race.send(());
                        }
                    }
                    None => {
                        self.spawn_resolve(id, None);
                    }
                }
            }
            Effect::Prefetch(id) => {
                let (race, wait) = oneshot::channel();
                let task = self.spawn_resolve(id.clone(), Some(wait));
                self.prefetch = Some(RunningPrefetch { id, task: task.abort_handle(), race: Some(race) });
            }
            Effect::CancelPrefetch(id) => {
                if let Some(p) = self.prefetch.take_if(|p| p.id == id) {
                    p.task.abort();
                    report(&tx, LogKind::Warn, format!("prefetch {id}: cancelled"));
                }
            }
            Effect::FetchDetails(id) => {
                tokio::task::spawn_blocking(move || {
                    let started = std::time::Instant::now();
                    let result = kinetube::watchpage::fetch(&id).map_err(|e| e.to_string());
                    let ms = started.elapsed().as_millis();
                    match &result {
                        Ok(_) => report(&tx, LogKind::Ok, format!("details {id}: watch page {ms} ms")),
                        Err(e) => report(&tx, LogKind::Err, format!("details {id}: {e}")),
                    }
                    let _ = tx.send(Msg::DetailsLoaded { id, result });
                });
            }
            Effect::FetchThumbnail(id) => {
                let (thumb_tx, picker) = (self.thumb_tx.clone(), self.picker.clone());
                tokio::task::spawn_blocking(move || {
                    let url = format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg");
                    if let Ok(thumb) = kinetube::thumbs::load(&id, &url, &picker) {
                        let _ = thumb_tx.send((id, thumb));
                    }
                });
            }
            Effect::StartPlayer { player, play } => {
                report(&tx, LogKind::Info, format!("player {}: start {:?} “{}”", player.0, play.mode, play.title));
                self.spawn_player(player, Launch::Window(self.backend.clone()), play);
            }
            Effect::StartTvPlayer { player, tv, play } => {
                report(&tx, LogKind::Info, format!("TV player {}: start “{}” on {}", player.0, play.title, tv.address));
                self.spawn_player(player, Launch::Tv(tv), play);
            }
            Effect::FindTvs => {
                tokio::task::spawn_blocking(move || {
                    report(&tx, LogKind::Info, "looking for Rokus on the network".into());
                    let found = kinetube::tv::discover(Duration::from_secs(3));
                    for f in &found {
                        let app = if f.has_app { "kinetube app installed" } else { "developer mode off" };
                        report(&tx, LogKind::Info, format!("found {} at {} ({app})", f.name, f.tv.address));
                    }
                    let _ = tx.send(Msg::TvsFound(found));
                });
            }
            Effect::ForgetPlayer(player) => {
                // Dropping the sender ends the task once it has run the
                // commands already queued, such as a Stop.
                self.players.remove(&player);
            }
            Effect::SaveTv(tv) => save_state("tv", "the TV", &saved::tv_text(&tv)),
            Effect::OpenUrl(url) => {
                let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
                let _ = std::process::Command::new(opener)
                    .arg(url)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
            }
            Effect::CopyText(text) => copy_to_clipboard(&text),
            Effect::SaveLook(look) => save_look(&look),
            Effect::SaveQueue(queue) => save_state("queue", "the Queue", &saved::queue_text(&queue)),
            Effect::SaveQuality(quality) => save_state("quality", "the Quality", &saved::quality_text(quality)),
            other => {
                let player = match &other {
                    Effect::Load { player, .. }
                    | Effect::TogglePause(player)
                    | Effect::Stop(player)
                    | Effect::Seek(player, _)
                    | Effect::PollStatus(player) => *player,
                    _ => return,
                };
                if let Some(ptx) = self.players.get(&player) {
                    if ptx.send(other).is_err() {
                        log(&format!("player {} task is gone", player.0));
                        self.players.remove(&player);
                    }
                } else {
                    log(&format!("no task for player {}", player.0));
                }
            }
        }
    }
}

/// How to start a Player: a window on this computer, or a TV.
enum Launch {
    Window(Arc<Backend>),
    Tv(Tv),
}

/// A running Player as its task drives it: a window (IINA or mpv) over its
/// IPC socket, or a TV over ECP. ECP calls block, so the TV's run in
/// `block_in_place`, which keeps the other tasks running.
enum Connection {
    Window { ipc: Ipc, socket: PathBuf },
    Tv(TvPlayer),
}

impl Connection {
    async fn start(player: PlayerId, launch: Launch, play: &Play) -> Result<Connection> {
        match launch {
            Launch::Window(backend) => {
                let socket = socket_path(player);
                let ipc = player::launch(&backend, &socket, play).await?;
                Ok(Connection::Window { ipc, socket })
            }
            Launch::Tv(tv) => tokio::task::block_in_place(|| {
                let mut p = TvPlayer::connect(&tv)?;
                p.start(play)?;
                Ok(Connection::Tv(p))
            }),
        }
    }

    async fn load(&mut self, play: &Play) -> Result<()> {
        match self {
            Connection::Window { ipc, .. } => ipc.load(play).await,
            Connection::Tv(tv) => tokio::task::block_in_place(|| tv.load(play)),
        }
    }

    async fn toggle_pause(&mut self) -> Result<()> {
        match self {
            Connection::Window { ipc, .. } => ipc.toggle_pause().await,
            Connection::Tv(tv) => tokio::task::block_in_place(|| tv.toggle_pause()),
        }
    }

    async fn stop(&mut self) -> Result<()> {
        match self {
            Connection::Window { ipc, .. } => ipc.stop().await,
            Connection::Tv(tv) => tokio::task::block_in_place(|| tv.stop()),
        }
    }

    async fn seek(&mut self, by: f64) -> Result<()> {
        match self {
            Connection::Window { ipc, .. } => ipc.seek(by).await,
            Connection::Tv(tv) => tokio::task::block_in_place(|| tv.seek(by)),
        }
    }

    async fn status(&mut self) -> Result<Status> {
        match self {
            Connection::Window { ipc, .. } => ipc.status().await,
            Connection::Tv(tv) => tokio::task::block_in_place(|| tv.status()),
        }
    }

    /// What the Log calls a Player that stopped answering.
    fn gone(&self) -> &'static str {
        match self {
            Connection::Window { .. } => "player closed",
            Connection::Tv(_) => "the TV stopped answering",
        }
    }
}

/// "player 2" or "TV player 3", as the Log names a Player.
fn player_label(player: PlayerId, launch: &Launch) -> String {
    match launch {
        Launch::Window(_) => format!("player {}", player.0),
        Launch::Tv(_) => format!("TV player {}", player.0),
    }
}

/// Owns one Player: starts it, then runs its commands in order. Reports
/// start failure and closure back to the app as Msgs. Ends when the Player
/// stops answering or the runtime drops `cmds` (`Effect::ForgetPlayer`).
/// Quitting kinetube sends a TV nothing, so it finishes its Video.
async fn player_task(
    player: PlayerId,
    launch: Launch,
    play: Play,
    mut cmds: mpsc::UnboundedReceiver<Effect>,
    tx: mpsc::UnboundedSender<Msg>,
) {
    let label = player_label(player, &launch);
    let mut conn = match Connection::start(player, launch, &play).await {
        Ok(conn) => {
            let _ = tx.send(Msg::PlayerStarted { player, result: Ok(()) });
            conn
        }
        Err(e) => {
            let e = format!("{e:#}");
            report(&tx, LogKind::Err, format!("{label} failed to start: {e}"));
            let _ = tx.send(Msg::PlayerStarted { player, result: Err(e) });
            return;
        }
    };
    report(&tx, LogKind::Ok, format!("{label} started"));
    let (mut was_ended, mut was_stopped) = (false, false);
    while let Some(e) = cmds.recv().await {
        let what = format!("{e:?}");
        if let Some(cmd) = describe(&e) {
            report(&tx, LogKind::Info, format!("{label} → {cmd}"));
        }
        let r = match e {
            Effect::Load { play, .. } => conn.load(&play).await,
            Effect::TogglePause(_) => conn.toggle_pause().await,
            Effect::Stop(_) => conn.stop().await,
            Effect::Seek(_, s) => conn.seek(s).await,
            Effect::PollStatus(_) => {
                let result = conn.status().await.map_err(|e| format!("{e:#}"));
                let closed = result.is_err();
                let (ended, stopped) = result.as_ref().map_or((false, false), |s| (s.ended, s.stopped));
                if ended && !was_ended {
                    report(&tx, LogKind::Info, format!("{label}: Video ended"));
                }
                if stopped && !was_stopped {
                    report(&tx, LogKind::Warn, format!("{label}: the kinetube app exited"));
                }
                (was_ended, was_stopped) = (ended, stopped);
                let _ = tx.send(Msg::PlayerStatus { player, result });
                if closed {
                    report(&tx, LogKind::Warn, format!("{label}: {}", conn.gone()));
                    break;
                }
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(err) = &r {
            log(&format!("{label}: {} failed: {err:#}", truncate(&what, 120)));
            let _ = tx.send(Msg::Log { text: format!("{label}: command failed: {err:#}"), kind: LogKind::Err });
            if conn.status().await.is_err() {
                let _ = tx.send(Msg::PlayerStatus { player, result: Err(conn.gone().into()) });
                break;
            }
        }
    }
    if let Connection::Window { socket, .. } = &conn {
        let _ = std::fs::remove_file(socket);
    }
}

/// A Player command as the Log shows it. Polls are not shown.
fn describe(e: &Effect) -> Option<String> {
    Some(match e {
        Effect::Load { play: Play { title, mode, start: None, .. }, .. } => format!("load {mode:?} “{title}”"),
        Effect::Load { play: Play { title, mode, start: Some(s), .. }, .. } => {
            format!("load {mode:?} “{title}” at {s:.0}s")
        }
        Effect::TogglePause(_) => "pause / resume".into(),
        Effect::Stop(_) => "stop".into(),
        Effect::Seek(_, s) => format!("seek {s:+.0}s"),
        _ => return None,
    })
}

/// Write a line to the debug log file and show it in the Log.
fn report(tx: &mpsc::UnboundedSender<Msg>, kind: LogKind, text: String) {
    log(&text);
    let _ = tx.send(Msg::Log { text, kind });
}

/// ~/.local/state/kinetube/<name> (or $XDG_STATE_HOME/kinetube/<name>):
/// state from the last run, such as `look` and `queue`. Not settings;
/// kinetube rewrites these files itself.
fn state_path(name: &str) -> PathBuf {
    let base = std::env::var("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/state"));
    base.join("kinetube").join(name)
}

/// The text of a state file, or empty when it is missing or unreadable.
fn read_state(name: &str) -> String {
    std::fs::read_to_string(state_path(name)).unwrap_or_default()
}

/// Write a state file whole: to a temporary file first, then renamed over
/// the old one, so quitting mid-write never leaves half a file.
fn save_state(name: &str, what: &str, text: &str) {
    let path = state_path(name);
    let tmp = path.with_extension("tmp");
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)) {
        log(&format!("saving {what} to {}: {e}", path.display()));
    }
}

fn load_look() -> Look {
    Look::parse(&read_state("look"))
}

fn save_look(look: &Look) {
    save_state("look", "the Look", &look.to_text());
}

fn load_queue() -> Vec<QueueEntry> {
    saved::parse_queue(&read_state("queue"))
}

fn log_path() -> PathBuf {
    let base = std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache"));
    base.join("kinetube").join("kinetube.log")
}

/// Append one line to ~/.cache/kinetube/kinetube.log. The file starts empty each run.
fn log(line: &str) {
    use std::io::Write;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() % 86400.0)
        .unwrap_or_default();
    let (h, m, s) = ((secs / 3600.0) as u32, (secs % 3600.0 / 60.0) as u32, secs % 60.0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_path()) {
        let _ = writeln!(f, "{h:02}:{m:02}:{s:06.3}Z {}", truncate(line, 400));
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { s.chars().take(max).collect::<String>() + "…" }
}

fn copy_to_clipboard(text: &str) {
    use std::io::Write;
    let candidates: &[&[&str]] = if cfg!(target_os = "macos") {
        &[&["pbcopy"]]
    } else {
        &[&["wl-copy"], &["xclip", "-selection", "clipboard"], &["xsel", "-b", "-i"]]
    };
    for cmd in candidates {
        if let Ok(mut child) = std::process::Command::new(cmd[0])
            .args(&cmd[1..])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            return;
        }
    }
}
