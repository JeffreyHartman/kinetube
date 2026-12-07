use kinetube::domain::QueueEntry;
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
        resume: None,
    }
}

#[test]
fn a_saved_queue_reads_back_the_same() {
    let live = QueueEntry {
        video: Video { id: "jfKfPfyJRdk".into(), title: "lofi hip hop radio".into(), live: true, ..Default::default() },
        mode: Mode::Listen,
        resume: None,
    };
    let queue = vec![entry("a1-_B2", "Rainy jazz cafe", Mode::Watch), live, entry("c3", "Synthwave", Mode::Listen)];
    assert_eq!(saved::parse_queue(&saved::queue_text(&queue, 0)), queue);
}

#[test]
fn a_resume_position_reads_back_the_same() {
    let half_watched = QueueEntry { resume: Some(61.5), ..entry("a1", "Rainy jazz cafe", Mode::Watch) };
    let queue = vec![half_watched, entry("b2", "Synthwave", Mode::Listen)];
    assert_eq!(saved::parse_queue(&saved::queue_text(&queue, 0)), queue);
}

#[test]
fn a_line_without_a_resume_position_starts_at_the_beginning() {
    let back = saved::parse_queue("Watch\ta1\t300\t\t\t\t\tTitle\n");
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].resume, None);
}

#[test]
fn tabs_and_line_breaks_in_a_title_do_not_break_the_file() {
    let queue = vec![entry("a1", "Rain\tand\njazz", Mode::Watch), entry("b2", "Second", Mode::Watch)];
    let back = saved::parse_queue(&saved::queue_text(&queue, 0));
    assert_eq!(back.len(), 2);
    assert_eq!(back[0].video.title, "Rain and jazz");
    assert_eq!(back[1], queue[1]);
}

#[test]
fn an_empty_queue_reads_back_empty() {
    assert_eq!(saved::parse_queue(&saved::queue_text(&[], 0)), vec![]);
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
    let text = format!("Watch\ta1\tnot-a-number\n{}", saved::queue_text(std::slice::from_ref(&good), 0));
    assert_eq!(saved::parse_queue(&text), vec![good]);
}

#[test]
fn a_saved_quality_reads_back_the_same() {
    use kinetube::domain::Quality;
    for q in Quality::ALL {
        assert_eq!(saved::parse_quality(&saved::quality_text(q)), q);
    }
    assert_eq!(saved::quality_text(Quality::P720), "quality = 720p\n");
}

#[test]
fn a_missing_or_damaged_quality_file_reads_as_1080p() {
    use kinetube::domain::Quality;
    assert_eq!(saved::parse_quality(""), Quality::P1080);
    assert_eq!(saved::parse_quality("quality = 4k\n"), Quality::P1080);
    assert_eq!(saved::parse_quality("\u{0}garbage"), Quality::P1080);
}

#[test]
fn a_saved_tv_reads_back_the_same() {
    use kinetube::domain::Tv;
    let tv = Tv { address: "192.168.1.172:8060".into(), serial: "X026009ABC12".into() };
    assert_eq!(saved::tv_text(&tv), "address = 192.168.1.172:8060\nserial = X026009ABC12\n");
    assert_eq!(saved::parse_tv(&saved::tv_text(&tv)), Some(tv));
}

#[test]
fn a_missing_or_damaged_tv_file_reads_as_no_tv() {
    assert_eq!(saved::parse_tv(""), None);
    assert_eq!(saved::parse_tv("address = 192.168.1.172:8060\n"), None, "no serial number");
    assert_eq!(saved::parse_tv("serial = X1\n"), None, "no address");
    assert_eq!(saved::parse_tv("\u{0}garbage"), None);
}

#[test]
fn a_current_entry_on_row_3_reads_back_the_same() {
    let queue = vec![entry("a1", "One", Mode::Watch), entry("b2", "Two", Mode::Watch), entry("c3", "Three", Mode::Listen)];
    let text = saved::queue_text(&queue, 2);
    assert_eq!(saved::parse_queue(&text), queue);
    assert_eq!(saved::parse_current(&text), 2);
}

#[test]
fn a_current_entry_past_the_last_row_reads_back_the_same() {
    let queue = vec![entry("a1", "One", Mode::Watch), entry("b2", "Two", Mode::Watch)];
    assert_eq!(saved::parse_current(&saved::queue_text(&queue, 2)), 2, "the Queue ran out and stopped");
}

#[test]
fn a_queue_in_the_old_format_has_row_1_as_the_current_entry() {
    let text = "Watch\ta1\t300\t\t\t\t\tOne\nListen\tb2\t300\t\t\t\t\tTwo\n";
    assert_eq!(saved::parse_queue(text).len(), 2);
    assert_eq!(saved::parse_current(text), 0);
}

#[test]
fn a_damaged_or_out_of_range_current_entry_reads_as_row_1() {
    let rows = "Watch\ta1\t300\t\t\t\t\tOne\nListen\tb2\t300\t\t\t\t\tTwo\n";
    for bad in ["current = 9", "current = 0", "current = -1", "current = two", "current =", "current = 4"] {
        let text = format!("{bad}\n{rows}");
        assert_eq!(saved::parse_queue(&text).len(), 2, "{bad}");
        assert_eq!(saved::parse_current(&text), 0, "{bad}");
    }
    assert_eq!(saved::parse_current(""), 0);
}
