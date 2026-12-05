use kinetube::domain::{Mode, Quality};
use kinetube::ytdlp::parse_resolved;

fn fixture() -> String {
    std::fs::read_to_string("tests/fixtures/video_full.json").unwrap()
}

#[test]
fn details_come_from_the_full_lookup() {
    let r = parse_resolved(&fixture()).unwrap();
    assert!(r.details.description.starts_with("🎼 | Listen on Spotify, Apple music and more"));
    assert_eq!(r.details.upload_date.as_deref(), Some("20200222"));
    assert_eq!(r.details.views, Some(12345));
    assert_eq!(r.details.likes, Some(678));
    assert_eq!(r.details.channel.as_deref(), Some("Lofi Girl"));
}

fn watch(r: &kinetube::domain::Resolved, q: Quality) -> Option<&str> {
    r.stream(Mode::Watch, q)
}

#[test]
fn each_quality_picks_the_english_h264_hls_stream_of_that_height() {
    // 9x-1: H.264 HLS with English audio. 9x-0 are the Arabic dub, 18 is an
    // Arabic MP4; 13x/24x/39x are video-only or VP9/AV1, which older Intel
    // Macs can't decode in hardware.
    let r = parse_resolved(&fixture()).unwrap();
    assert_eq!(watch(&r, Quality::P1080), Some("https://stream.test/96-1"));
    assert_eq!(watch(&r, Quality::P720), Some("https://stream.test/95-1"));
    assert_eq!(watch(&r, Quality::P480), Some("https://stream.test/94-1"));
    assert_eq!(watch(&r, Quality::P360), Some("https://stream.test/93-1"));
}

#[test]
fn the_lookup_keeps_one_watch_stream_per_height() {
    let r = parse_resolved(&fixture()).unwrap();
    let heights: Vec<u32> = r.watch.iter().map(|w| w.height).collect();
    assert_eq!(heights, vec![1080, 720, 480, 360, 240, 144]);
    assert_eq!(r.tallest(), Some(1080));
}

#[test]
fn a_video_that_tops_out_lower_plays_its_tallest_stream() {
    let json = r#"{"id":"x","title":"t","formats":[
      {"format_id":"93","url":"https://stream.test/93","protocol":"m3u8_native","vcodec":"avc1.4D401E","acodec":"mp4a.40.2","height":360,"ext":"mp4","language":"en"},
      {"format_id":"95","url":"https://stream.test/95","protocol":"m3u8_native","vcodec":"avc1.4D401F","acodec":"mp4a.40.2","height":720,"ext":"mp4","language":"en"},
      {"format_id":"248","url":"https://stream.test/248","protocol":"https","vcodec":"vp9","acodec":"opus","height":1080,"ext":"webm","language":"en"}
    ]}"#;
    let r = parse_resolved(json).unwrap();
    assert_eq!(r.tallest(), Some(720), "VP9 does not count");
    assert_eq!(watch(&r, Quality::P1080), Some("https://stream.test/95"));
    assert_eq!(watch(&r, Quality::P480), Some("https://stream.test/93"));
}

#[test]
fn a_quality_below_every_height_plays_the_shortest_stream() {
    let json = r#"{"id":"x","title":"t","formats":[
      {"format_id":"94","url":"https://stream.test/94","protocol":"m3u8_native","vcodec":"avc1.4D401E","acodec":"mp4a.40.2","height":480,"ext":"mp4"},
      {"format_id":"95","url":"https://stream.test/95","protocol":"m3u8_native","vcodec":"avc1.4D401F","acodec":"mp4a.40.2","height":720,"ext":"mp4"}
    ]}"#;
    let r = parse_resolved(json).unwrap();
    assert_eq!(watch(&r, Quality::P360), Some("https://stream.test/94"));
}

#[test]
fn english_audio_wins_over_a_taller_dub() {
    // Only the dub reaches 1080p: kinetube plays English at 720p.
    let json = r#"{"id":"x","title":"t","formats":[
      {"format_id":"95-1","url":"https://stream.test/95-1","protocol":"m3u8_native","vcodec":"avc1.4D401F","acodec":"mp4a.40.2","height":720,"ext":"mp4","language":"en"},
      {"format_id":"96-0","url":"https://stream.test/96-0","protocol":"m3u8_native","vcodec":"avc1.640028","acodec":"mp4a.40.2","height":1080,"ext":"mp4","language":"ar"}
    ]}"#;
    let r = parse_resolved(json).unwrap();
    assert_eq!(watch(&r, Quality::P1080), Some("https://stream.test/95-1"));
}

#[test]
fn listen_stream_is_audio_only_m4a() {
    let r = parse_resolved(&fixture()).unwrap();
    assert_eq!(r.stream(Mode::Listen, Quality::P1080), Some("https://stream.test/140"));
}

#[test]
fn without_hls_the_muxed_h264_mp4_is_used() {
    let json = r#"{"id":"x","title":"t","formats":[
      {"format_id":"18","url":"https://stream.test/18","protocol":"https","vcodec":"avc1.42001E","acodec":"mp4a.40.2","height":360,"ext":"mp4"},
      {"format_id":"248","url":"https://stream.test/248","protocol":"https","vcodec":"vp9","acodec":"none","height":1080,"ext":"webm"},
      {"format_id":"251","url":"https://stream.test/251","protocol":"https","vcodec":"none","acodec":"opus","ext":"webm"}
    ]}"#;
    let r = parse_resolved(json).unwrap();
    assert_eq!(watch(&r, Quality::P1080), Some("https://stream.test/18"));
    assert_eq!(r.stream(Mode::Listen, Quality::P1080), Some("https://stream.test/251"), "opus when no m4a");
}

#[test]
fn a_video_with_no_usable_format_has_no_watch_stream() {
    let json = r#"{"id":"x","title":"t","formats":[
      {"format_id":"399","url":"https://stream.test/399","protocol":"https","vcodec":"av01.0.08M.08","acodec":"none","height":1080,"ext":"mp4"}
    ]}"#;
    let r = parse_resolved(json).unwrap();
    assert_eq!(watch(&r, Quality::P1080), None);
    assert_eq!(r.listen, None);
}

#[test]
fn a_live_stream_without_audio_only_formats_listens_through_its_combined_stream() {
    // Live streams only offer combined HLS formats.
    let json = r#"{"id":"x","title":"t","formats":[
      {"format_id":"93","url":"https://stream.test/93","protocol":"m3u8_native","vcodec":"avc1.4D401E","acodec":"mp4a.40.2","height":360,"ext":"mp4"},
      {"format_id":"96","url":"https://stream.test/96","protocol":"m3u8_native","vcodec":"avc1.640028","acodec":"mp4a.40.2","height":1080,"ext":"mp4"}
    ]}"#;
    let r = parse_resolved(json).unwrap();
    assert_eq!(watch(&r, Quality::P1080), Some("https://stream.test/96"));
    assert_eq!(r.stream(Mode::Listen, Quality::P1080), Some("https://stream.test/93"), "smallest combined stream");
}
