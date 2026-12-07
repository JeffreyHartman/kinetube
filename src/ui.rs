//! Drawing. Reads `App` state, never changes it. The Look decides the
//! colors (a `Palette` per Theme) and how the screen is split (Layout).
//! Every Layout has the tabs line on top and the Now Playing bar below.

use crate::app::{App, DetailsState, InputMode, ListState, LogKind, LogLine, Tab, TICK_MS};
use crate::domain::{Feed, Mode, Quality, Video};
use crate::look::{Layout, Theme};
use crate::thumbs::Thumbnail;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout as Split, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Cell, Clear, Paragraph, Row, Table, TableState, Wrap};
use ratatui_image::{FilterType, Resize, StatefulImage};
use std::collections::HashMap;

const SPINNER: [&str; 4] = ["◐", "◓", "◑", "◒"];

/// Things the UI owns that the app core does not: decoded thumbnails and an
/// animation counter.
pub struct View {
    pub thumbs: HashMap<String, Thumbnail>,
    pub frame: u64,
    /// Terminal cell height divided by width, from the image picker's font
    /// size. Sizes the thumbnail area so a 16:9 image fills its width.
    pub cell_aspect: f32,
}

/// One Theme's colors.
struct Palette {
    /// None keeps the terminal's own background or text color.
    bg: Option<Color>,
    fg: Option<Color>,
    accent: Color,
    /// Channel names and good news in the log.
    accent2: Color,
    /// Success lines in the log.
    ok: Color,
    dim: Color,
    muted: Color,
    border: Color,
    select_bg: Color,
    bar_bg: Color,
    badge_fg: Color,
    warn: Color,
    error: Color,
    border_type: BorderType,
    badge: &'static str,
    cursor: &'static str,
    /// Panel titles in capitals.
    upper: bool,
}

const CLASSIC: Palette = Palette {
        bg: None,
        fg: None,
        accent: Color::Red,
        accent2: Color::Red,
        ok: Color::Green,
        dim: Color::DarkGray,
        muted: Color::Gray,
        border: Color::DarkGray,
        select_bg: Color::Rgb(60, 20, 20),
        bar_bg: Color::Rgb(30, 30, 30),
        badge_fg: Color::White,
        warn: Color::Yellow,
        error: Color::LightRed,
        border_type: BorderType::Rounded,
        badge: " kinetube ",
        cursor: "▶ ",
        upper: false,
};

const PHOSPHOR: Palette = Palette {
        bg: Some(Color::Rgb(2, 12, 4)),
        fg: Some(Color::Rgb(80, 250, 120)),
        accent: Color::Rgb(190, 255, 200),
        accent2: Color::Rgb(120, 255, 150),
        ok: Color::Rgb(120, 255, 150),
        dim: Color::Rgb(30, 115, 50),
        muted: Color::Rgb(55, 185, 85),
        border: Color::Rgb(25, 95, 40),
        select_bg: Color::Rgb(15, 65, 28),
        bar_bg: Color::Rgb(6, 32, 12),
        badge_fg: Color::Rgb(2, 12, 4),
        warn: Color::Rgb(220, 255, 140),
        error: Color::Rgb(255, 110, 90),
        border_type: BorderType::Plain,
        badge: " KINETUBE ",
        cursor: "> ",
        upper: true,
};

const AMBER: Palette = Palette {
        bg: Some(Color::Rgb(14, 8, 0)),
        fg: Some(Color::Rgb(255, 176, 0)),
        accent: Color::Rgb(255, 220, 130),
        accent2: Color::Rgb(255, 200, 70),
        ok: Color::Rgb(255, 200, 70),
        dim: Color::Rgb(125, 78, 0),
        muted: Color::Rgb(205, 135, 0),
        border: Color::Rgb(110, 68, 0),
        select_bg: Color::Rgb(70, 40, 0),
        bar_bg: Color::Rgb(34, 20, 0),
        badge_fg: Color::Rgb(14, 8, 0),
        warn: Color::Rgb(255, 235, 170),
        error: Color::Rgb(255, 90, 40),
        border_type: BorderType::Double,
        badge: " KINETUBE ",
        cursor: "» ",
        upper: true,
};

const CYBERPUNK: Palette = Palette {
        bg: Some(Color::Rgb(12, 4, 28)),
        fg: Some(Color::Rgb(215, 220, 255)),
        accent: Color::Rgb(255, 46, 170),
        accent2: Color::Rgb(0, 235, 255),
        ok: Color::Rgb(0, 235, 255),
        dim: Color::Rgb(95, 80, 150),
        muted: Color::Rgb(160, 150, 215),
        border: Color::Rgb(0, 115, 140),
        select_bg: Color::Rgb(75, 10, 85),
        bar_bg: Color::Rgb(30, 10, 55),
        badge_fg: Color::Rgb(12, 4, 28),
        warn: Color::Rgb(255, 230, 0),
        error: Color::Rgb(255, 60, 90),
        border_type: BorderType::Thick,
        badge: " ▚ KINETUBE ▞ ",
        cursor: "▸ ",
        upper: false,
};

fn palette(theme: Theme) -> &'static Palette {
    match theme {
        Theme::Classic => &CLASSIC,
        Theme::Phosphor => &PHOSPHOR,
        Theme::Amber => &AMBER,
        Theme::Cyberpunk => &CYBERPUNK,
    }
}

impl Palette {
    fn base(&self) -> Style {
        let mut s = Style::new();
        if let Some(c) = self.bg {
            s = s.bg(c);
        }
        if let Some(c) = self.fg {
            s = s.fg(c);
        }
        s
    }
    fn dim(&self) -> Style {
        Style::new().fg(self.dim)
    }
    fn title(&self, s: &str) -> String {
        if self.upper { s.to_uppercase() } else { s.to_string() }
    }
    fn block(&self, title: &str) -> Block<'static> {
        let b = Block::default()
            .borders(Borders::ALL)
            .border_type(self.border_type)
            .border_style(Style::new().fg(self.border));
        if title.is_empty() {
            b
        } else {
            b.title(Span::styled(self.title(title), Style::new().fg(self.accent).bold()))
        }
    }
}

pub fn draw(f: &mut Frame, app: &App, view: &mut View) {
    let th = palette(app.look().theme);
    let layout = app.look().layout;
    let log = app.log();
    let full = f.area();
    f.buffer_mut().set_style(full, th.base());

    let bar_h = if layout == Layout::Ticker { 3 } else { 2 };
    let [top, body, bar] =
        Split::vertical([Constraint::Length(1), Constraint::Min(5), Constraint::Length(bar_h)]).areas(f.area());
    draw_tabs(f, top, app, th);
    let queue = app.tab() == Tab::Queue;

    match layout {
        Layout::Classic | Layout::LogStrip => {
            let [main, log_area] = Split::vertical([
                Constraint::Min(5),
                Constraint::Length(if layout == Layout::LogStrip { 8 } else { 0 }),
            ])
            .areas(body);
            let [left, right] =
                Split::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(main);
            draw_left(f, left, app, view, th, false);
            draw_right(f, right, app, view, th, queue);
            if layout == Layout::LogStrip {
                draw_log(f, log_area, log, th);
            }
        }
        Layout::LogColumn => {
            let [left, mid, right] = Split::horizontal([
                Constraint::Percentage(45),
                Constraint::Percentage(30),
                Constraint::Fill(1),
            ])
            .areas(body);
            draw_left(f, left, app, view, th, false);
            draw_right(f, mid, app, view, th, queue);
            draw_log(f, right, log, th);
        }
        Layout::TopBand => {
            let band_h = (body.height / 2).clamp(8, 16);
            let [band, list] = Split::vertical([Constraint::Length(band_h), Constraint::Min(4)]).areas(body);
            let [info, log_area] =
                Split::horizontal([Constraint::Fill(1), Constraint::Percentage(34)]).areas(band);
            if queue {
                draw_queue_keys(f, info, th);
            } else {
                draw_preview_wide(f, info, app, view, th);
            }
            draw_log(f, log_area, log, th);
            draw_left(f, list, app, view, th, true);
        }
        Layout::Ticker => {
            draw_left(f, body, app, view, th, true);
        }
    }

    let ticker = (layout == Layout::Ticker).then(|| log.last()).flatten();
    draw_bar(f, bar, app, view.frame, th, ticker);
    if app.input_mode() == InputMode::Quality {
        draw_quality(f, app, th);
    }
    if app.input_mode() == InputMode::Tvs {
        draw_tvs(f, app, th);
    }
    if app.help_open() {
        draw_help(f, th);
    }
}

/// The Quality picker: the four heights, the current one marked, and a note
/// on heights the playing Video cannot reach.
fn draw_quality(f: &mut Frame, app: &App, th: &Palette) {
    let tops_out = app.playing_tops_out();
    let lines: Vec<Line> = Quality::ALL
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let mut spans = vec![Span::raw(format!("{:>5}", q.name()))];
            if let Some(top) = tops_out.filter(|t| *t < q.height()) {
                spans.push(Span::styled(format!("  this Video tops out at {top}p"), th.dim()));
            }
            picker_row(th, i == app.quality_cursor(), *q == app.quality(), spans)
        })
        .collect();
    draw_picker(f, th, 44, " Quality · Enter pick · Esc close ", lines);
}

/// The TV list: the Rokus a scan found, the TV that plays now marked, and
/// Rokus without the kinetube app greyed out.
fn draw_tvs(f: &mut Frame, app: &App, th: &Palette) {
    let title = " TV list · Enter pick · Esc close ";
    let Some(found) = app.tv_list() else {
        let lines = vec![Line::from(Span::styled("  Looking for Rokus…", th.dim()))];
        return draw_picker(f, th, 52, title, lines);
    };
    if found.is_empty() {
        let lines = vec![Line::from(Span::styled("  No Roku answered", th.dim()))];
        return draw_picker(f, th, 52, title, lines);
    }
    let now = app.saved_tv().map(|tv| &tv.serial);
    let lines: Vec<Line> = found
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let name = if t.has_app() {
                Span::raw(t.name.clone())
            } else {
                Span::styled(format!("{}  {}", t.name, t.app.label()), th.dim())
            };
            picker_row(th, i == app.tv_cursor(), Some(&t.tv.serial) == now, vec![name])
        })
        .collect();
    draw_picker(f, th, 52, title, lines);
}

/// One row of a picker: the cursor if `here`, a dot if it is the `current`
/// choice, then `spans`.
fn picker_row<'a>(th: &Palette, here: bool, current: bool, spans: Vec<Span<'a>>) -> Line<'a> {
    let cursor = if here { th.cursor.to_string() } else { " ".repeat(th.cursor.chars().count()) };
    let mark = if current { "●" } else { " " };
    let line = Line::from([vec![Span::raw(format!("{cursor}{mark} "))], spans].concat());
    if here { line.style(Style::new().bg(th.select_bg).bold()) } else { line }
}

/// A small box of `lines` in the middle of the screen, over everything.
fn draw_picker(f: &mut Frame, th: &Palette, width: u16, title: &str, lines: Vec<Line>) {
    let w = width.min(f.area().width.saturating_sub(4));
    let h = (lines.len() as u16 + 2).min(f.area().height.saturating_sub(2));
    let area = Rect {
        x: (f.area().width.saturating_sub(w)) / 2,
        y: (f.area().height.saturating_sub(h)) / 2,
        width: w,
        height: h,
    };
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(lines).style(th.base()).block(th.block(title).add_modifier(Modifier::BOLD)),
        area,
    );
}

fn draw_left(f: &mut Frame, area: Rect, app: &App, view: &View, th: &Palette, wide: bool) {
    if app.tab() == Tab::Queue {
        draw_queue(f, area, app, th);
    } else {
        draw_list(f, area, app, view.frame, th, wide);
    }
}

fn draw_right(f: &mut Frame, area: Rect, app: &App, view: &mut View, th: &Palette, queue: bool) {
    if queue {
        draw_queue_keys(f, area, th);
    } else {
        draw_preview(f, area, app, view, th);
    }
}

fn draw_tabs(f: &mut Frame, area: Rect, app: &App, th: &Palette) {
    let mut spans = vec![Span::styled(th.badge, Style::new().bg(th.accent).fg(th.badge_fg).bold())];
    for (i, t) in Tab::ALL.iter().enumerate() {
        let mut name = t.title().to_string();
        if *t == Tab::Channel {
            if let Some(Feed::Channel { name: n, .. }) = app.feed_of(Tab::Channel) {
                name = truncate(n, 18);
            }
        }
        if *t == Tab::Queue && !app.queue().is_empty() {
            name = format!("Queue ({})", app.queue().len());
        }
        let label = format!(" {} {} ", i + 1, name);
        spans.push(if *t == app.tab() {
            Span::styled(label, Style::new().fg(th.accent).bold().underlined())
        } else {
            Span::styled(label, Style::new().fg(th.muted))
        });
    }
    f.render_widget(Line::from(spans), area);
    f.render_widget(Line::from(Span::styled("? help ", th.dim())).alignment(Alignment::Right), area);
}

fn list_title(app: &App) -> String {
    let feed = app.feed_of(app.tab()).map(Feed::label).unwrap_or_else(|| match app.tab() {
        Tab::Search => "Search: press s".into(),
        Tab::Channel => "Channel: press c on a Video".into(),
        t => t.title().into(),
    });
    let filter = app.input();
    if app.input_mode() == InputMode::Normal && !filter.is_empty() {
        format!(" {feed} · filter “{filter}” ({}) ", app.visible().len())
    } else {
        format!(" {feed} ")
    }
}

fn draw_list(f: &mut Frame, area: Rect, app: &App, frame: u64, th: &Palette, wide: bool) {
    let block = th.block(&list_title(app));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let typing = matches!(app.input_mode(), InputMode::Filter | InputMode::Search);
    let [rows_area, input_area] =
        Split::vertical([Constraint::Min(1), Constraint::Length(if typing { 1 } else { 0 })]).areas(inner);

    match app.list_state() {
        ListState::Empty => {
            let hint = match app.tab() {
                Tab::Search => "Press s and type what to search YouTube for.",
                Tab::Channel => "Select a Video and press c to open its Channel.",
                _ => "",
            };
            f.render_widget(Paragraph::new(hint).style(th.dim()).wrap(Wrap { trim: true }), rows_area);
        }
        ListState::Loading => {
            let s = SPINNER[(frame / 5) as usize % SPINNER.len()];
            f.render_widget(Paragraph::new(format!("{s} Loading…")).style(th.dim()), rows_area);
        }
        ListState::Failed(e) => {
            f.render_widget(
                Paragraph::new(format!("Could not load this list:\n\n{e}\n\nPress r to retry."))
                    .style(Style::new().fg(th.error))
                    .wrap(Wrap { trim: true }),
                rows_area,
            );
        }
        ListState::Ready => {
            let rows: Vec<Row> = app.visible().iter().map(|v| video_row(v, th)).collect();
            if rows.is_empty() {
                f.render_widget(Paragraph::new("Nothing here.").style(th.dim()), rows_area);
            } else {
                let widths: Vec<Constraint> = if wide {
                    vec![Constraint::Fill(1), Constraint::Length(28), Constraint::Length(8)]
                } else {
                    vec![Constraint::Fill(1), Constraint::Length(16), Constraint::Length(8)]
                };
                let table = Table::new(rows, widths)
                    .row_highlight_style(Style::new().bg(th.select_bg).bold())
                    .highlight_symbol(th.cursor);
                let mut state = TableState::default().with_selected(Some(app.cursor()));
                f.render_stateful_widget(table, rows_area, &mut state);
            }
        }
    }

    if typing {
        let prompt = match app.input_mode() {
            InputMode::Filter => "/ ".to_string(),
            _ => match app.feed_of(Tab::Channel) {
                Some(Feed::Channel { name, .. }) if app.tab() == Tab::Channel => {
                    format!("Search {}: ", truncate(name, 20))
                }
                _ => "Search YouTube: ".into(),
            },
        };
        f.render_widget(
            Line::from(vec![
                Span::styled(prompt, Style::new().fg(th.accent).bold()),
                Span::raw(app.input().to_string()),
                Span::styled("█", Style::new().fg(th.accent)),
            ]),
            input_area,
        );
    }
}

fn video_row(v: &Video, th: &Palette) -> Row<'static> {
    let length = if v.live {
        Span::styled("LIVE", Style::new().fg(th.accent).bold())
    } else {
        Span::styled(v.duration.map(fmt_duration).unwrap_or_default(), th.dim())
    };
    let mut cells = vec![
        Cell::from(v.title.clone()),
        Cell::from(Span::styled(v.channel.clone().unwrap_or_default(), Style::new().fg(th.muted))),
    ];
    cells.push(Cell::from(Line::from(length).alignment(Alignment::Right)));
    Row::new(cells)
}

fn draw_thumb(f: &mut Frame, area: Rect, app: &App, view: &mut View, th: &Palette) {
    let Some(v) = app.selected() else { return };
    match view.thumbs.get_mut(&v.id) {
        Some(Thumbnail::Iterm2(img)) => f.render_widget(&*img, area),
        Some(Thumbnail::Scaled(proto)) => f.render_stateful_widget(
            StatefulImage::default().resize(Resize::Scale(Some(FilterType::Triangle))),
            area,
            proto,
        ),
        None => f.render_widget(Paragraph::new("…").style(th.dim()).alignment(Alignment::Center), area),
    }
}

fn draw_preview(f: &mut Frame, area: Rect, app: &App, view: &mut View, th: &Palette) {
    let block = th.block("");
    let inner = block.inner(area);
    f.render_widget(block, area);
    if app.selected().is_none() {
        return;
    }
    let img_h = ((inner.width as f32 * 9.0 / 16.0 / view.cell_aspect.max(1.0)).round() as u16)
        .clamp(3, inner.height / 2);
    let [img_area, text_area] = Split::vertical([Constraint::Length(img_h), Constraint::Min(1)]).areas(inner);
    draw_thumb(f, img_area, app, view, th);
    let mut lines = vec![Line::from("")];
    lines.extend(preview_lines(app, th));
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), text_area);
}

/// Thumbnail on the left, Details beside it.
fn draw_preview_wide(f: &mut Frame, area: Rect, app: &App, view: &mut View, th: &Palette) {
    let block = th.block("");
    let inner = block.inner(area);
    f.render_widget(block, area);
    if app.selected().is_none() {
        return;
    }
    let img_w = ((inner.height as f32 * view.cell_aspect.max(1.0) * 16.0 / 9.0).round() as u16)
        .min(inner.width / 2);
    let [img_area, _, text_area] =
        Split::horizontal([Constraint::Length(img_w), Constraint::Length(2), Constraint::Min(10)]).areas(inner);
    draw_thumb(f, img_area, app, view, th);
    f.render_widget(Paragraph::new(preview_lines(app, th)).wrap(Wrap { trim: false }), text_area);
}

fn preview_lines(app: &App, th: &Palette) -> Vec<Line<'static>> {
    let Some(v) = app.selected() else { return vec![] };
    let mut lines = vec![Line::from(Span::styled(v.title.clone(), Style::new().fg(th.accent).bold()))];
    let details = app.details(&v.id);
    let channel = match &details {
        DetailsState::Ready(d) => d.channel.clone().or(v.channel.clone()),
        _ => v.channel.clone(),
    };
    let mut meta = vec![];
    if let Some(c) = channel {
        meta.push(Span::styled(c, Style::new().fg(th.accent2)));
    }
    if v.live {
        meta.push(Span::styled("  ● LIVE", Style::new().fg(th.accent).bold()));
    } else if let Some(d) = v.duration {
        meta.push(Span::styled(format!("  {}", fmt_duration(d)), th.dim()));
    }
    lines.push(Line::from(meta));
    match details {
        DetailsState::Ready(d) => {
            let mut stats = vec![];
            if let Some(n) = d.views.or(v.views) {
                stats.push(format!("{} views", fmt_count(n)));
            }
            if let Some(n) = d.likes {
                stats.push(format!("{} likes", fmt_count(n)));
            }
            if let Some(date) = d.upload_date.as_deref().map(fmt_date) {
                stats.push(date);
            }
            lines.push(Line::from(Span::styled(stats.join(" · "), th.dim())));
            lines.push(Line::from(""));
            lines.extend(d.description.lines().map(|l| Line::from(l.to_string())));
        }
        DetailsState::Loading => lines.push(Line::from(Span::styled("Loading details…", th.dim()))),
        DetailsState::Failed(e) => lines.push(Line::from(Span::styled(e, Style::new().fg(th.error)))),
        DetailsState::Unknown => {}
    }
    lines
}

fn draw_log(f: &mut Frame, area: Rect, log: &[LogLine], th: &Palette) {
    let block = th.block(" log ");
    let inner = block.inner(area);
    f.render_widget(block, area);
    let n = inner.height as usize;
    let lines: Vec<Line> = log[log.len().saturating_sub(n)..].iter().map(|l| log_line(l, th)).collect();
    f.render_widget(Paragraph::new(lines), inner);
}

fn log_line(l: &LogLine, th: &Palette) -> Line<'static> {
    let color = match l.kind {
        LogKind::Info => th.muted,
        LogKind::Ok => th.ok,
        LogKind::Warn => th.warn,
        LogKind::Err => th.error,
    };
    Line::from(vec![
        Span::styled(format!("[{:>6.1}] ", (l.ticks * TICK_MS) as f64 / 1000.0), th.dim()),
        Span::styled(l.text.clone(), Style::new().fg(color)),
    ])
}

fn draw_queue(f: &mut Frame, area: Rect, app: &App, th: &Palette) {
    let block = th.block(" Queue ");
    let inner = block.inner(area);
    f.render_widget(block, area);
    let queue = app.queue();
    if queue.is_empty() {
        f.render_widget(
            Paragraph::new("Nothing queued. Press a on a Video to add it, A to add it in Listen.")
                .style(th.dim())
                .wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }
    let playing = app.queue_playing_row();
    let finding = app.queue_finding_stream();
    // Rows above the Current entry were skipped or left unfinished. Past the
    // last row, every row is behind the Queue.
    let current = app.current_entry();
    let behind = current.unwrap_or(queue.len());
    let times: Vec<String> = (0..queue.len()).map(|i| queue_time(&queue[i].video, app.queue_played(i))).collect();
    let time_width = times.iter().map(|t| t.chars().count()).max().unwrap_or(0) as u16;
    let rows: Vec<Row> = queue
        .iter()
        .zip(times)
        .enumerate()
        .map(|(i, (e, time))| {
            // Marks go before the title, which the pane may cut off.
            let listen = if e.mode == Mode::Listen { "Listen · " } else { "" };
            let title = &e.video.title;
            let time = Cell::from(Line::from(time).right_aligned());
            if Some(i) == finding {
                Row::new(vec![Cell::from(format!("…  {}. finding stream · {listen}{title}", i + 1)), time])
                    .style(Style::new().fg(th.warn))
            } else if Some(i) == playing {
                Row::new(vec![Cell::from(format!("♪  {}. {listen}{title}", i + 1)), time])
                    .style(Style::new().fg(th.accent))
            } else if Some(i) == current {
                Row::new(vec![Cell::from(format!("●  {}. {listen}{title}", i + 1)), time])
                    .style(Style::new().fg(th.accent))
            } else if i < behind {
                Row::new(vec![Cell::from(format!("·  {}. {listen}{title}", i + 1)), time]).style(th.dim())
            } else {
                Row::new(vec![Cell::from(format!("   {}. {listen}{title}", i + 1)), time.style(th.dim())])
            }
        })
        .collect();
    let asking = app.input_mode() == InputMode::ClearQueue;
    let [rows_area, ask_area] =
        Split::vertical([Constraint::Min(1), Constraint::Length(if asking { 1 } else { 0 })]).areas(inner);
    let table = Table::new(rows, [Constraint::Fill(1), Constraint::Length(time_width)])
        .row_highlight_style(Style::new().bg(th.select_bg).bold())
        .highlight_symbol(th.cursor);
    let mut state = TableState::default().with_selected(Some(app.cursor()));
    f.render_stateful_widget(table, rows_area, &mut state);
    if asking {
        f.render_widget(
            Line::from(Span::styled("Clear the Queue? (y/n)", Style::new().fg(th.warn).bold())),
            ask_area,
        );
    }
}

fn draw_queue_keys(f: &mut Frame, area: Rect, th: &Palette) {
    let block = th.block("");
    let inner = block.inner(area);
    f.render_widget(block, area);
    let text = vec![
        Line::from(Span::styled(th.title("Queue keys"), Style::new().fg(th.accent).bold())),
        Line::from(""),
        Line::from("Enter  play this row"),
        Line::from("d      remove this Video"),
        Line::from("J K    move this Video down / up"),
        Line::from("C      clear the Queue"),
        Line::from("Space  pause / resume"),
        Line::from("n      next in the Queue"),
        Line::from("← →    seek 10s"),
        Line::from("p      switch Active Player"),
    ];
    f.render_widget(Paragraph::new(text), inner);
}

fn draw_bar(f: &mut Frame, area: Rect, app: &App, frame: u64, th: &Palette, ticker: Option<&LogLine>) {
    let rows: Vec<Rect> = Split::vertical(vec![Constraint::Length(1); area.height as usize]).split(area).to_vec();
    let on_tv = if app.active_is_tv() { "  · on the TV" } else { "" };
    let np = match app.now_playing() {
        Some(s) if s.stopped => Line::from(vec![
            Span::styled(" ■ ", Style::new().fg(th.accent).bold()),
            Span::styled("The kinetube app on the TV is closed. The next play opens it.", th.dim()),
        ]),
        Some(s) => {
            let icon = if s.paused { "⏸" } else { "▶" };
            let pos = s.position.map(|p| fmt_duration(p as u64)).unwrap_or_else(|| "--:--".into());
            let dur = s.duration.map(|d| fmt_duration(d as u64)).unwrap_or_else(|| "--:--".into());
            let (pi, pn) = app.player_count();
            let mut spans = vec![
                Span::styled(format!(" {icon} "), Style::new().fg(th.accent).bold()),
                Span::styled(s.title.clone().unwrap_or_else(|| "loading…".into()), Style::new().bold()),
                Span::styled(format!("  {pos} / {dur}"), th.dim()),
            ];
            let left = app.queue().len();
            if left > 0 {
                spans.push(Span::styled(format!("  · {left} in the Queue"), th.dim()));
            }
            spans.push(Span::styled(on_tv, th.dim()));
            if pn > 1 {
                spans.push(Span::styled(format!("  · player {pi}/{pn}"), th.dim()));
            }
            Line::from(spans)
        }
        None if app.active_player().is_some() => {
            let s = SPINNER[(frame / 5) as usize % SPINNER.len()];
            let what = if app.active_is_tv() { "starting the TV" } else { "starting player" };
            Line::from(Span::styled(format!(" {s} {what}…"), th.dim()))
        }
        None => Line::from(Span::styled(" Nothing playing", th.dim())),
    };
    f.render_widget(np.style(Style::new().bg(th.bar_bg)), rows[0]);

    let mut next = 1;
    if let Some(l) = ticker {
        let mut line = log_line(l, th);
        line.spans.insert(0, Span::styled(" » ", Style::new().fg(th.accent).bold()));
        f.render_widget(line, rows[next]);
        next += 1;
    }

    let hint = match app.message() {
        Some(m) => Line::from(Span::styled(format!(" {m}"), Style::new().fg(th.warn))),
        None if app.waiting() > 0 => {
            let s = SPINNER[(frame / 5) as usize % SPINNER.len()];
            Line::from(Span::styled(format!(" {s} finding stream…"), Style::new().fg(th.warn)))
        }
        None => Line::from(Span::styled(
            // Space pause is left to the help screen, so c channel fits.
            " Enter play · l listen · a queue · t TV · P new player · c channel · / filter · s search · n next",
            th.dim(),
        )),
    };
    f.render_widget(hint, rows[next]);
}

fn draw_help(f: &mut Frame, th: &Palette) {
    let rows = [
        ("Move", "j k ↑ ↓ · PgUp PgDn · g G top/bottom"),
        ("Tabs", "1–6 · Tab / Shift-Tab"),
        ("Filter this list", "/ then type · Enter keep · Esc clear"),
        ("Search YouTube", "s (on a Channel tab: search that Channel)"),
        ("Play", "Enter · l listen (audio only)"),
        ("Queue", "a add · A add in Listen · 5 Queue tab (Enter play here · d remove · C clear)"),
        ("Queue rows", "J K move the row down / up (Queue tab)"),
        ("New player", "P play in another window · p switch Active Player"),
        ("TV", "t play on the TV (Watch only) · t again: the TV list"),
        ("Player", "Space pause · n next · ← → seek 10s"),
        ("Channel", "c open the selected Video's Channel"),
        ("Links", "o open in browser · y copy link"),
        ("Look", "T next Theme · L next Layout (remembered)"),
        ("Quality", "Q pick the picture height (remembered)"),
        ("Other", "r reload · ? help · q quit (Players keep playing)"),
    ];
    let w = 72.min(f.area().width.saturating_sub(4));
    let h = (rows.len() as u16 + 4).min(f.area().height.saturating_sub(2));
    let area = Rect {
        x: (f.area().width.saturating_sub(w)) / 2,
        y: (f.area().height.saturating_sub(h)) / 2,
        width: w,
        height: h,
    };
    f.render_widget(Clear, area);
    let lines: Vec<Line> = rows
        .iter()
        .map(|(k, v)| {
            Line::from(vec![
                Span::styled(format!("{k:>16}  "), Style::new().fg(th.accent).bold()),
                Span::raw(*v),
            ])
        })
        .collect();
    f.render_widget(
        Paragraph::new(lines)
            .style(th.base())
            .block(th.block(" Keys · any key closes ").add_modifier(Modifier::BOLD)),
        area,
    );
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let t: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{t}…")
    }
}

/// "played/length" for a Queue row, such as "2:32/3:31". A Video never
/// started shows "0:00/3:31"; a live one shows "live".
fn queue_time(video: &Video, played: Option<f64>) -> String {
    let played = fmt_duration(played.unwrap_or(0.0).max(0.0) as u64);
    match video.duration {
        _ if video.live => "live".into(),
        Some(d) => format!("{played}/{}", fmt_duration(d)),
        None => played,
    }
}

fn fmt_duration(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

fn fmt_count(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{:.1}K", n as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1}M", n as f64 / 1e6),
        _ => format!("{:.1}B", n as f64 / 1e9),
    }
}

fn fmt_date(d: &str) -> String {
    if d.len() == 8 { format!("{}-{}-{}", &d[0..4], &d[4..6], &d[6..8]) } else { d.to_string() }
}
