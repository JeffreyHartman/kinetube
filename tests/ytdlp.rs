use kinetube::domain::Feed;
use kinetube::ytdlp::{LOOKUP_CLIENTS, YtDlp, feed_target, keep_newest_cached_player, parse_feed, resolve_args};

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

#[test]
fn a_lookup_asks_only_the_web_embedded_and_tv_samsung_clients() {
    // web_embedded gives the H.264 HLS Watch Streams, tv_samsung format 18
    // and the Listen audio; asking no other client saves 0.2–0.3 s.
    let args = resolve_args("abc123");
    let at = args.iter().position(|a| a == "--extractor-args").expect("no --extractor-args");
    assert_eq!(args[at + 1], "youtube:player_client=web_embedded,tv_samsung");
}

/// A fake yt-dlp: it writes each run's arguments to `calls`, then fails
/// with `error` on stderr when asked the lookup clients, and otherwise
/// prints a real lookup's JSON.
fn fake_ytdlp(dir: &std::path::Path, error: &str) -> YtDlp {
    let bin = dir.join("yt-dlp");
    let script = format!(
        "#!/bin/sh\n\
         echo \"$*\" >> '{calls}'\n\
         case \"$*\" in *web_embedded*) echo '{error}' >&2; exit 1;; esac\n\
         cat '{json}'\n",
        calls = dir.join("calls").display(),
        json = std::fs::canonicalize("tests/fixtures/video_full.json").unwrap().display(),
    );
    std::fs::write(&bin, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    YtDlp::new(bin, "safari".into(), None)
}

fn calls(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("calls")).unwrap().lines().map(String::from).collect()
}

const EMBED_DISABLED: &str = "ERROR: [youtube] MeJVWBSsPAY: Video unavailable. \
    Playback on other websites has been disabled by the video owner";

#[tokio::test]
async fn an_embed_disabled_video_is_looked_up_once_more_with_the_default_clients() {
    let dir = tempfile::tempdir().unwrap();
    let y = fake_ytdlp(dir.path(), EMBED_DISABLED);
    let resolved = y.resolve("MeJVWBSsPAY").await.unwrap();
    assert!(!resolved.watch.is_empty());
    let calls = calls(dir.path());
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls[0].contains(LOOKUP_CLIENTS), "{calls:?}");
    assert!(!calls[1].contains("--extractor-args"), "{calls:?}");
}

#[tokio::test]
async fn a_prefetch_retries_an_embed_disabled_video_too() {
    let dir = tempfile::tempdir().unwrap();
    let y = fake_ytdlp(dir.path(), EMBED_DISABLED);
    assert!(y.prefetch("MeJVWBSsPAY").await.is_ok());
    assert_eq!(calls(dir.path()).len(), 2);
}

#[tokio::test]
async fn any_other_lookup_error_is_not_retried() {
    let dir = tempfile::tempdir().unwrap();
    let y = fake_ytdlp(dir.path(), "ERROR: [youtube] abc123: Video unavailable. This video is private");
    let err = y.resolve("abc123").await.unwrap_err();
    assert!(err.to_string().contains("This video is private"), "{err:#}");
    assert_eq!(calls(dir.path()).len(), 1);
}

/// A cached player file in yt-dlp's `challenge-solver` folder, `age_secs` old.
fn cached_player(dir: &std::path::Path, name: &str, age_secs: u64) {
    let path = dir.join(name);
    std::fs::write(&path, "{}").unwrap();
    let modified = std::time::SystemTime::now() - std::time::Duration::from_secs(age_secs);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(modified).unwrap();
}

fn files_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn only_the_newest_cached_player_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    cached_player(dir.path(), "player,3Aold.js.json", 3 * 86400);
    cached_player(dir.path(), "player,3Anewest.js.json", 60);
    cached_player(dir.path(), "player,3Amiddle.js.json", 86400);
    keep_newest_cached_player(dir.path());
    assert_eq!(files_in(dir.path()), ["player,3Anewest.js.json"]);
}

/// yt-dlp keeps its solver scripts in the same folder, as `lib.json` and
/// `core.json` (`ScriptType` in yt-dlp's ejs.py). Only `player:<url>` keys
/// are players.
#[test]
fn the_cleanup_leaves_yt_dlps_other_files_alone() {
    let dir = tempfile::tempdir().unwrap();
    cached_player(dir.path(), "lib.json", 3 * 86400);
    cached_player(dir.path(), "core.json", 2 * 86400);
    cached_player(dir.path(), "player,3Aold.js.json", 86400);
    cached_player(dir.path(), "player,3Anewest.js.json", 60);
    keep_newest_cached_player(dir.path());
    assert_eq!(files_in(dir.path()), ["core.json", "lib.json", "player,3Anewest.js.json"]);
}

#[test]
fn a_newer_solver_script_does_not_count_as_the_newest_player() {
    let dir = tempfile::tempdir().unwrap();
    cached_player(dir.path(), "player,3Aonly.js.json", 86400);
    cached_player(dir.path(), "lib.json", 60);
    keep_newest_cached_player(dir.path());
    assert_eq!(files_in(dir.path()), ["lib.json", "player,3Aonly.js.json"]);
}

#[test]
fn an_empty_or_missing_player_cache_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    keep_newest_cached_player(dir.path());
    assert!(files_in(dir.path()).is_empty());
    let missing = dir.path().join("challenge-solver");
    keep_newest_cached_player(&missing);
    assert!(!missing.exists());
}
