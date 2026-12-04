use kinetube::ytdlp::parse_resolved;

fn fixture() -> String {
    std::fs::read_to_string("tests/fixtures/video_full.json").unwrap()
}

#[test]
fn details_come_from_the_full_lookup() {
    let r = parse_resolved(&fixture(), 1080).unwrap();
    assert!(r.details.description.starts_with("🎼 | Listen on Spotify, Apple music and more"));
    assert_eq!(r.details.upload_date.as_deref(), Some("20200222"));
    assert_eq!(r.details.views, Some(12345));
    assert_eq!(r.details.likes, Some(678));
    assert_eq!(r.details.channel.as_deref(), Some("Lofi Girl"));
}

#[test]
fn watch_stream_is_english_h264_hls_at_the_height_cap() {
    // 96-1: 1080p H.264 HLS with English audio. 96-0 is the Arabic dub;
    // 137/248/399 are video-only or VP9/AV1, which older Intel Macs can't decode in hardware.
    let r = parse_resolved(&fixture(), 1080).unwrap();
    assert_eq!(r.watch.as_deref(), Some("https://stream.test/96-1"));
}

#[test]
fn lower_height_cap_picks_a_smaller_english_stream() {
    let r = parse_resolved(&fixture(), 720).unwrap();
    assert_eq!(r.watch.as_deref(), Some("https://stream.test/95-1"));
}

#[test]
fn listen_stream_is_audio_only_m4a() {
    let r = parse_resolved(&fixture(), 1080).unwrap();
    assert_eq!(r.listen.as_deref(), Some("https://stream.test/140"));
}

#[test]
fn without_hls_the_muxed_h264_mp4_is_used() {
    let json = r#"{"id":"x","title":"t","formats":[
      {"format_id":"18","url":"https://stream.test/18","protocol":"https","vcodec":"avc1.42001E","acodec":"mp4a.40.2","height":360,"ext":"mp4"},
      {"format_id":"248","url":"https://stream.test/248","protocol":"https","vcodec":"vp9","acodec":"none","height":1080,"ext":"webm"},
      {"format_id":"251","url":"https://stream.test/251","protocol":"https","vcodec":"none","acodec":"opus","ext":"webm"}
    ]}"#;
    let r = parse_resolved(json, 1080).unwrap();
    assert_eq!(r.watch.as_deref(), Some("https://stream.test/18"));
    assert_eq!(r.listen.as_deref(), Some("https://stream.test/251"), "opus when no m4a");
}

#[test]
fn a_video_with_no_usable_format_has_no_watch_stream() {
    let json = r#"{"id":"x","title":"t","formats":[
      {"format_id":"399","url":"https://stream.test/399","protocol":"https","vcodec":"av01.0.08M.08","acodec":"none","height":1080,"ext":"mp4"}
    ]}"#;
    let r = parse_resolved(json, 1080).unwrap();
    assert_eq!(r.watch, None);
    assert_eq!(r.listen, None);
}

#[test]
fn a_live_stream_without_audio_only_formats_listens_through_its_combined_stream() {
    // Live streams only offer combined HLS formats.
    let json = r#"{"id":"x","title":"t","formats":[
      {"format_id":"93","url":"https://stream.test/93","protocol":"m3u8_native","vcodec":"avc1.4D401E","acodec":"mp4a.40.2","height":360,"ext":"mp4"},
      {"format_id":"96","url":"https://stream.test/96","protocol":"m3u8_native","vcodec":"avc1.640028","acodec":"mp4a.40.2","height":1080,"ext":"mp4"}
    ]}"#;
    let r = parse_resolved(json, 1080).unwrap();
    assert_eq!(r.watch.as_deref(), Some("https://stream.test/96"));
    assert_eq!(r.listen.as_deref(), Some("https://stream.test/93"), "smallest combined stream");
}
