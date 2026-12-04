//! Drawing. Reads `App` state, never changes it. Layout:
//! tabs line / list (left) + preview (right) / Now Playing bar.

use crate::app::{App, DetailsState, InputMode, ListState, Tab};
use crate::domain::{Feed, Video};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Clear, Paragraph, Row, Table, TableState, Wrap,
};
use ratatui_image::{FilterType, Resize, StatefulImage};
use crate::thumbs::Thumbnail;
use std::collections::HashMap;

const ACCENT: Color = Color::Red;
const DIM: Style = Style::new().fg(Color::DarkGray);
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

pub fn draw(f: &mut Frame, app: &App, view: &mut View) {
    let [top, body, bar] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(5), Constraint::Length(2)])
            .areas(f.area());
    draw_tabs(f, top, app);
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(body);
    if app.tab() == Tab::Queue {
        draw_queue(f, left, app);
        draw_now_playing_panel(f, right, app);
    } else {
        draw_list(f, left, app, view.frame);
        draw_preview(f, right, app, view);
    }
    draw_bar(f, bar, app, view.frame);
    if app.help_open() {
        draw_help(f);
    }
}

fn draw_tabs(f: &mut Frame, area: Rect, app: &App) {
    let mut spans = vec![Span::styled(" kinetube ", Style::new().bg(ACCENT).fg(Color::White).bold())];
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
            Span::styled(label, Style::new().fg(ACCENT).bold().underlined())
        } else {
            Span::styled(label, Style::new().fg(Color::Gray))
        });
    }
    f.render_widget(Line::from(spans), area);
    f.render_widget(Line::from(Span::styled("? help ", DIM)).alignment(Alignment::Right), area);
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

fn draw_list(f: &mut Frame, area: Rect, app: &App, frame: u64) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(DIM)
        .title(Span::styled(list_title(app), Style::new().bold()));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let typing = app.input_mode() != InputMode::Normal;
    let [rows_area, input_area] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(if typing { 1 } else { 0 }),
    ])
    .areas(inner);

    match app.list_state() {
        ListState::Empty => {
            let hint = match app.tab() {
                Tab::Search => "Press s and type what to search YouTube for.",
                Tab::Channel => "Select a Video and press c to open its Channel.",
                _ => "",
            };
            f.render_widget(Paragraph::new(hint).style(DIM).wrap(Wrap { trim: true }), rows_area);
        }
        ListState::Loading => {
            let s = SPINNER[(frame / 5) as usize % SPINNER.len()];
            f.render_widget(Paragraph::new(format!("{s} Loading…")).style(DIM), rows_area);
        }
        ListState::Failed(e) => {
            f.render_widget(
                Paragraph::new(format!("Could not load this list:\n\n{e}\n\nPress r to retry."))
                    .style(Style::new().fg(Color::LightRed))
                    .wrap(Wrap { trim: true }),
                rows_area,
            );
        }
        ListState::Ready => {
            let rows: Vec<Row> = app.visible().iter().map(|v| video_row(v)).collect();
            if rows.is_empty() {
                f.render_widget(Paragraph::new("Nothing here.").style(DIM), rows_area);
            } else {
                let table = Table::new(
                    rows,
                    [Constraint::Fill(1), Constraint::Length(16), Constraint::Length(8)],
                )
                .row_highlight_style(Style::new().bg(Color::Rgb(60, 20, 20)).bold())
                .highlight_symbol("▶ ");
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
                Span::styled(prompt, Style::new().fg(ACCENT).bold()),
                Span::raw(app.input().to_string()),
                Span::styled("█", Style::new().fg(ACCENT)),
            ]),
            input_area,
        );
    }
}

fn video_row(v: &Video) -> Row<'static> {
    let length = if v.live {
        Span::styled("LIVE", Style::new().fg(ACCENT).bold())
    } else {
        Span::styled(v.duration.map(fmt_duration).unwrap_or_default(), DIM)
    };
    Row::new(vec![
        Cell::from(v.title.clone()),
        Cell::from(Span::styled(v.channel.clone().unwrap_or_default(), Style::new().fg(Color::Gray))),
        Cell::from(Line::from(length).alignment(Alignment::Right)),
    ])
}

fn draw_preview(f: &mut Frame, area: Rect, app: &App, view: &mut View) {
    let block = Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(DIM);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let Some(v) = app.selected() else { return };

    // A 16:9 image W cells wide needs W * 9/16 / cell_aspect rows.
    let img_h = ((inner.width as f32 * 9.0 / 16.0 / view.cell_aspect.max(1.0)).round() as u16)
        .clamp(3, inner.height / 2);
    let [img_area, text_area] =
        Layout::vertical([Constraint::Length(img_h), Constraint::Min(1)]).areas(inner);
    match view.thumbs.get_mut(&v.id) {
        Some(Thumbnail::Iterm2(img)) => f.render_widget(&*img, img_area),
        Some(Thumbnail::Scaled(proto)) => f.render_stateful_widget(
            // Scale, not the default Fit: Fit never enlarges, and YouTube's
            // thumbnails are smaller than the area on most screens.
            StatefulImage::default().resize(Resize::Scale(Some(FilterType::Triangle))),
            img_area,
            proto,
        ),
        None => f.render_widget(
            Paragraph::new("…").style(DIM).alignment(Alignment::Center),
            img_area,
        ),
    }

    let mut lines = vec![
        Line::from(""),
        Line::from(Span::styled(v.title.clone(), Style::new().bold())),
    ];
    let details = app.details(&v.id);
    let channel = match &details {
        DetailsState::Ready(d) => d.channel.clone().or(v.channel.clone()),
        _ => v.channel.clone(),
    };
    let mut meta = vec![];
    if let Some(c) = channel {
        meta.push(Span::styled(c, Style::new().fg(ACCENT)));
    }
    if v.live {
        meta.push(Span::styled("  ● LIVE", Style::new().fg(ACCENT).bold()));
    } else if let Some(d) = v.duration {
        meta.push(Span::styled(format!("  {}", fmt_duration(d)), DIM));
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
            lines.push(Line::from(Span::styled(stats.join(" · "), DIM)));
            lines.push(Line::from(""));
            lines.extend(d.description.lines().map(|l| Line::from(l.to_string())));
        }
        DetailsState::Loading => lines.push(Line::from(Span::styled("Loading details…", DIM))),
        DetailsState::Failed(e) => {
            lines.push(Line::from(Span::styled(e, Style::new().fg(Color::LightRed))))
        }
        DetailsState::Unknown => {}
    }
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), text_area);
}

fn draw_queue(f: &mut Frame, area: Rect, app: &App) {
    let (pos, count) = app.player_count();
    let title = if count == 0 {
        " Queue ".to_string()
    } else {
        format!(" Queue · player {pos}/{count} ")
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(DIM)
        .title(Span::styled(title, Style::new().bold()));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let queue = app.queue();
    let waiting = app.waiting_for_queue();
    if queue.is_empty() && waiting.is_empty() {
        f.render_widget(
            Paragraph::new("Nothing queued. Press a on a Video to add it, A to add it as audio only.")
                .style(DIM)
                .wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }
    let current = app.now_playing().and_then(|s| s.queue_pos);
    let rows: Vec<Row> = queue
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mark = if Some(i) == current { "♪ " } else { "  " };
            let style = if Some(i) == current { Style::new().fg(ACCENT) } else { Style::new() };
            Row::new(vec![Cell::from(format!("{mark}{}. {t}", i + 1))]).style(style)
        })
        .chain(waiting.iter().map(|t| {
            Row::new(vec![Cell::from(format!("  …  {t}  (finding stream)"))]).style(DIM)
        }))
        .collect();
    let table = Table::new(rows, [Constraint::Fill(1)])
        .row_highlight_style(Style::new().bg(Color::Rgb(60, 20, 20)).bold())
        .highlight_symbol("▶ ");
    let mut state = TableState::default().with_selected(Some(app.cursor()));
    f.render_stateful_widget(table, inner, &mut state);
}

fn draw_now_playing_panel(f: &mut Frame, area: Rect, _app: &App) {
    let block = Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(DIM);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let text = vec![
        Line::from(Span::styled("Queue keys", Style::new().bold())),
        Line::from(""),
        Line::from("Enter  jump to this entry"),
        Line::from("d      remove it"),
        Line::from("Space  pause / resume"),
        Line::from("n      next entry"),
        Line::from("← →    seek 10s"),
        Line::from("p      switch Active Player"),
    ];
    f.render_widget(Paragraph::new(text), inner);
}

fn draw_bar(f: &mut Frame, area: Rect, app: &App, frame: u64) {
    let [line1, line2] = Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);
    let np = match app.now_playing() {
        Some(s) => {
            let icon = if s.paused { "⏸" } else { "▶" };
            let pos = s.position.map(|p| fmt_duration(p as u64)).unwrap_or_else(|| "--:--".into());
            let dur = s.duration.map(|d| fmt_duration(d as u64)).unwrap_or_else(|| "--:--".into());
            let (pi, pn) = app.player_count();
            let mut spans = vec![
                Span::styled(format!(" {icon} "), Style::new().fg(ACCENT).bold()),
                Span::styled(s.title.clone().unwrap_or_else(|| "loading…".into()), Style::new().bold()),
                Span::styled(format!("  {pos} / {dur}"), DIM),
            ];
            if let (Some(p), n) = (s.queue_pos, s.queue.len()) {
                if n > 1 {
                    spans.push(Span::styled(format!("  · {}/{} in queue", p + 1, n), DIM));
                }
            }
            if pn > 1 {
                spans.push(Span::styled(format!("  · player {pi}/{pn}"), DIM));
            }
            Line::from(spans)
        }
        None if app.active_player().is_some() => {
            let s = SPINNER[(frame / 5) as usize % SPINNER.len()];
            Line::from(Span::styled(format!(" {s} starting player…"), DIM))
        }
        None => Line::from(Span::styled(" Nothing playing", DIM)),
    };
    f.render_widget(np.style(Style::new().bg(Color::Rgb(30, 30, 30))), line1);

    let hint = match app.message() {
        Some(m) => Line::from(Span::styled(format!(" {m}"), Style::new().fg(Color::Yellow))),
        None if app.waiting() > 0 => {
            let s = SPINNER[(frame / 5) as usize % SPINNER.len()];
            Line::from(Span::styled(format!(" {s} finding stream…"), Style::new().fg(Color::Yellow)))
        }
        None => Line::from(Span::styled(
            " Enter play · l listen · a queue · P new player · c channel · / filter · s search · Space pause · n next",
            DIM,
        )),
    };
    f.render_widget(hint, line2);
}

fn draw_help(f: &mut Frame) {
    let rows = [
        ("Move", "j k ↑ ↓ · PgUp PgDn · g G top/bottom"),
        ("Tabs", "1–6 · Tab / Shift-Tab"),
        ("Filter this list", "/ then type · Enter keep · Esc clear"),
        ("Search YouTube", "s (on a Channel tab: search that Channel)"),
        ("Play", "Enter · l listen (audio only)"),
        ("Queue", "a add · A add as audio only · 5 Queue tab"),
        ("New player", "P play in another window · p switch Active Player"),
        ("Player", "Space pause · n next · ← → seek 10s"),
        ("Channel", "c open the selected Video's Channel"),
        ("Links", "o open in browser · y copy link"),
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
                Span::styled(format!("{k:>16}  "), Style::new().fg(ACCENT).bold()),
                Span::raw(*v),
            ])
        })
        .collect();
    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" Keys · any key closes ")
                .add_modifier(Modifier::BOLD),
        ),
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
