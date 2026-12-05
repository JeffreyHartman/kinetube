# 0004: A TV Player is a sideloaded Roku app, and kinetube holds its Queue

**Status:** accepted, 2026-12-04

## Context

The goal is to watch on the TV without ads and with a Queue that works. The Roku YouTube app plays many ads, and queueing from a phone is unreliable. The test TV is a TCL 50S425 on Roku OS 16.0.4.

Tests on 2026-12-04:

- Roku's built-in "Play on Roku" (`POST :8060/input/15985`) returns 404 on this firmware. Roku Media Player (2213) opens but ignores web URLs.
- A sideloaded SceneGraph app (three files) played a format 18 googlevideo URL resolved on the Mac.
- The same app with `streamFormat = "hls"` played YouTube's combined H.264 HLS Stream (format 95, 720p). This is the Stream that Watch already picks for IINA (ADR 0002). The IP lock on googlevideo URLs causes no problem, because the TV and the Mac share the home IP.

## Decision

A TV Player is a small Roku app that kinetube sideloads in developer mode and controls over ECP (port 8060). Commands go to the app as `launch/dev` and `input` parameters. Now Playing comes from `query/media-player`. The TV gets the same combined HLS Stream as IINA, so the Mac does no work during playback.

The TV plays one Video at a time. The Queue stays in kinetube (ADR 0005).

## Considered options

- **Drive the Roku YouTube app over the Lounge API**, the way a phone does. This fixes queueing but keeps the ads. Rejected.
- **A DASH manifest, or an ffmpeg remux of separate video and audio into HLS on the Mac.** Both were planned for when only format 18 worked. YouTube's combined HLS made both unnecessary. Revisit them only if YouTube drops combined HLS.
- **The Queue held on the TV as a playlist.** It would keep playing with the Mac closed. Entries added hours earlier would expire, though, because Streams last about 6 hours. ADR 0005 covers the Queue for every Player.

## Consequences

- When `kine` quits or the Mac sleeps, the TV finishes the current Video and plays nothing after it.
- Developer mode allows one sideloaded app per Roku, installed by hand through the TV's web page. A Roku without developer mode cannot be a TV Player.
- ECP must be set to Enabled on the Roku, not Limited.
- Quality tops out at 1080p, the tallest combined HLS Stream YouTube serves.
