use kinetube::domain::Feed;
use kinetube::ytdlp::{feed_target, parse_feed, resolve_args};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("tests/fixtures/{name}")).unwrap()
}

#[test]
fn search_results_become_videos_in_order() {
    let videos = parse_feed(&fixture("search_flat.json")).unwrap();
    assert_eq!(videos.len(), 5);
    let first = &videos[0];
    assert_eq!(first.id, "rFZHOHl-L8A");
    assert_eq!(first.title, "lofi hip hop radio 📚 beats to relax/study to");
    assert_eq!(first.channel.as_deref(), Some("Lofi Girl"));
    assert_eq!(
        first.channel_url.as_deref(),
        Some("https://www.youtube.com/channel/UCSJ4gkVC6NrvII8umztf0Ow")
    );
    assert!(first.live, "a live stream is marked live");
    assert_eq!(first.duration, None);
}

#[test]
fn subscription_feed_keeps_durations() {
    let videos = parse_feed(&fixture("subs_flat.json")).unwrap();
    assert_eq!(videos[0].id, "n61ULEU7CO0");
    assert_eq!(videos[0].duration, Some(22258));
    assert!(!videos[0].live);
}

#[test]
fn a_video_knows_its_page_and_thumbnail() {
    let videos = parse_feed(&fixture("subs_flat.json")).unwrap();
    assert_eq!(videos[0].page_url(), "https://www.youtube.com/watch?v=n61ULEU7CO0");
    assert_eq!(
        videos[0].thumbnail_url(),
        "https://i.ytimg.com/vi/n61ULEU7CO0/mqdefault.jpg"
    );
}

#[test]
fn each_feed_maps_to_a_ytdlp_target() {
    assert_eq!(feed_target(&Feed::Home), ":ytrec");
    assert_eq!(feed_target(&Feed::Subscriptions), ":ytsubs");
    assert_eq!(feed_target(&Feed::WatchLater), ":ytwatchlater");
    assert_eq!(feed_target(&Feed::Search("lofi beats".into())), "ytsearch40:lofi beats");
    let chan = "https://www.youtube.com/channel/UCSJ4gkVC6NrvII8umztf0Ow";
    assert_eq!(
        feed_target(&Feed::Channel { name: "Lofi Girl".into(), url: chan.into(), query: None }),
        format!("{chan}/videos")
    );
    assert_eq!(
        feed_target(&Feed::Channel {
            name: "Lofi Girl".into(),
            url: chan.into(),
            query: Some("rain & jazz".into())
        }),
        format!("{chan}/search?query=rain%20%26%20jazz")
    );
}

#[test]
fn a_lookup_skips_ytdlps_format_test() {
    // kinetube chooses the Streams itself (parse_resolved). yt-dlp's own
    // format test waits 2 s and downloads part of a Stream on every lookup.
    let args = resolve_args("abc123");
    assert!(args.contains(&"--no-check-formats".to_string()), "{args:?}");
    assert_eq!(args.last().map(String::as_str), Some("https://www.youtube.com/watch?v=abc123"));
}
