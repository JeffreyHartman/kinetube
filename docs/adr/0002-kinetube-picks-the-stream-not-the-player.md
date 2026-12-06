# 0002: kinetube picks each Stream with yt-dlp; the Player never looks up YouTube itself

**Status:** accepted, 2026-12-03

## Context

mpv and IINA can play a YouTube page URL directly through their built-in yt-dlp hook. Three problems ruled that out on the target Mac:

1. **CPU.** Left to its defaults, the Player chose VP9 video, which the Intel GPU cannot decode. IINA measured 174% CPU, with stutter. The same video as H.264 measured 12%.
2. **Audio.** At 1080p, YouTube serves video and audio as separate streams. IINA ignored mpv's `audio-file` option and played the video silent. An `edl://` URL that joins the two streams did not play in IINA at all.
3. **Speed.** Each lookup takes about 10 seconds, mostly yt-dlp solving YouTube's JavaScript challenge through deno. A lookup that starts only after Enter means a 10-second wait every time.

## Decision

kinetube runs `yt-dlp -J` itself (`ytdlp::YtDlp::resolve`). One call returns the Details and every format. `ytdlp::parse_resolved` chooses:

- **Watch:** one format per height with H.264 (`avc1`) video *and* audio. English audio comes first across all heights (YouTube adds dubbed tracks), then HLS within a height. Above 360p, YouTube's combined streams are all HLS. `Resolved::stream` picks the height for the Quality: the tallest at or below it, else the shortest.
- **Listen:** audio only. It prefers English, then m4a, then bitrate.

The Player receives a direct Stream URL and runs with `ytdl=no`. Prefetch starts the lookup when the cursor rests on a Video, and for each Queue entry. yt-dlp runs with `--no-check-formats`: its own format test waits 2 s and downloads part of a Stream, and kinetube does not use the format yt-dlp would pick.

## Consequences

- Watch quality tops out at YouTube's combined HLS streams, which reach 1080p. That's enough for the target screens.
- Streams expire after about 6 hours. The app looks up a Stream again after 4 hours. Queue entries are Prefetched one at a time whenever no lookup runs, and again once their Stream is 4 hours old, so the Queue rarely waits for a lookup.
- yt-dlp stays the only code that gets Streams. When YouTube changes, update yt-dlp, not kinetube. Details now come from the watch page; see 0003.
- On macOS, yt-dlp must be the folder build (`yt-dlp_macos.zip`). The single-file build unpacks itself into a new temp folder on every run, and XProtect rescans it each time, which adds about 30 seconds per call. Stream lookups now go through a helper on a Python venv first, and fall back to the folder build; see 0006.
