use kinetube::app::QueueEntry;
use kinetube::domain::{Mode, Video};
use kinetube::saved;

fn entry(id: &str, title: &str, mode: Mode) -> QueueEntry {
    QueueEntry {
        video: Video {
            id: id.into(),
            title: title.into(),
            channel: Some("Lofi Girl".into()),
            channel_url: Some("https://www.youtube.com/channel/UCSJ4gkVC6NrvII8umztf0Ow".into()),
            duration: Some(3725),
            views: Some(1234),
            live: false,
        },
        mode,
    }
}

#[test]
fn a_saved_queue_reads_back_the_same() {
    let live = QueueEntry {
        video: Video { id: "jfKfPfyJRdk".into(), title: "lofi hip hop radio".into(), live: true, ..Default::default() },
        mode: Mode::Listen,
    };
    let queue = vec![entry("a1-_B2", "Rainy jazz cafe", Mode::Watch), live, entry("c3", "Synthwave", Mode::Listen)];
    assert_eq!(saved::parse_queue(&saved::queue_text(&queue)), queue);
}

#[test]
fn tabs_and_line_breaks_in_a_title_do_not_break_the_file() {
    let queue = vec![entry("a1", "Rain\tand\njazz", Mode::Watch), entry("b2", "Second", Mode::Watch)];
    let back = saved::parse_queue(&saved::queue_text(&queue));
    assert_eq!(back.len(), 2);
    assert_eq!(back[0].video.title, "Rain and jazz");
    assert_eq!(back[1], queue[1]);
}

#[test]
fn an_empty_queue_reads_back_empty() {
    assert_eq!(saved::parse_queue(&saved::queue_text(&[])), vec![]);
}

#[test]
fn a_missing_or_damaged_file_reads_as_an_empty_queue() {
    assert_eq!(saved::parse_queue(""), vec![]);
    assert_eq!(saved::parse_queue("theme = Amber\nlayout = Ticker\n"), vec![]);
    assert_eq!(saved::parse_queue("\u{0}\u{1}garbage\tWatch\n"), vec![]);
    assert_eq!(saved::parse_queue("Sing\ta1\t300\t\t\t\t\tTitle\n"), vec![], "unknown Mode");
}

#[test]
fn a_damaged_line_drops_only_that_entry() {
    let good = entry("b2", "Rainy jazz cafe", Mode::Watch);
    let text = format!("Watch\ta1\tnot-a-number\n{}", saved::queue_text(std::slice::from_ref(&good)));
    assert_eq!(saved::parse_queue(&text), vec![good]);
}
