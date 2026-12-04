# 0001: On macOS, Players are IINA windows controlled through mpv's IPC socket

**Status:** accepted, 2026-12-03

## Context

kinetube needs a Player it can control after launch: Now Playing, Queue, pause, next, seek, and reusing one window. mpv's JSON IPC socket (`--input-ipc-server`) gives all of that, and on Linux kinetube uses mpv directly.

Intel Macs that stop at macOS 14 cannot run current mpv. The official mpv Intel builds target macOS 15 and crash on launch with a missing Swift symbol. Homebrew no longer ships Intel bottles, and source builds need full Xcode.

IINA runs on these Macs and embeds mpv. It accepts mpv options as `--mpv-<name>=<value>`, so it was tested with `--mpv-input-ipc-server=PATH`. The socket opened, and `loadfile` (replace and append-play), `get_property` (media-title, time-pos, duration, pause, playlist, hwdec-current), `playlist-next` and `set_property pause` all worked. Decoding stayed on `videotoolbox`.

## Decision

On macOS, `Backend::Iina` launches IINA with `iina-cli` and controls it through the mpv socket. Elsewhere, `Backend::Mpv` runs mpv with the same socket. `player.rs` speaks one protocol to both.

## Consequences

- IINA quirks the code works around:
  - Loads can start paused. `Ipc::load(.., Placement::Now)` and `launch` send `set_property pause false`.
  - `iina-cli` reads stdin when it is not a TTY. `launch` passes `--no-stdin`.
  - `iina-cli` rejects options that start with `--no-`. Pass `--mpv-<name>=no` instead.
  - IINA can only start with a file, so a Player launches with its first Stream instead of idle.
  - IINA opens the socket *before* it loads that first file, and the load replaces the playlist. A Queue addition sent in that gap is lost. `player::wait_ready` holds `launch` until the first Video is in the Queue.
  - mpv names a Queue entry by its Stream URL until the entry plays. `App` keeps a Stream→title map so the Queue tab shows titles.
- Socket paths live in `/tmp`. macOS `$TMPDIR` is long, and Unix socket paths max out around 104 bytes.
- If a future IINA drops socket support, the fallback is an mpv build that runs on macOS 14. Without one, kinetube loses Now Playing and the Queue on macOS.
