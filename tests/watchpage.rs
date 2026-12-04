//! Watch page HTML → Details. The fixture is a real page cut down to the
//! parts the parser reads.

use kinetube::watchpage::parse_details;

#[test]
fn reads_details_from_a_watch_page() {
    let html = std::fs::read_to_string("tests/fixtures/watch_page.html").unwrap();
    let d = parse_details(&html).unwrap();
    assert!(d.description.starts_with("🎼 | Listen on Spotify, Apple music and more"));
    assert_eq!(d.views, Some(651847121));
    assert_eq!(d.likes, Some(3478406));
    assert_eq!(d.upload_date.as_deref(), Some("20220712"));
    assert_eq!(d.channel.as_deref(), Some("Lofi Girl"));
    assert_eq!(d.channel_url.as_deref(), Some("https://www.youtube.com/channel/UCSJ4gkVC6NrvII8umztf0Ow"));
}

#[test]
fn a_page_without_player_data_is_an_error() {
    assert!(parse_details("<html>Sign in to confirm you're not a bot</html>").is_err());
}
