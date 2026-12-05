# Ideas: the look

Ideas for a retro, hacker-terminal look. Each one must show real data or stay cheap on the hardware target. Constant animation costs CPU that video playback needs.

Status: themes (1) and the log pane (2) are built, as Themes and Layouts (see `GLOSSARY.md`). The rest are not built.

## In the app

1. **Themes.** Green phosphor, amber CRT, and cyberpunk magenta/cyan, picked with one setting. Every other visual idea draws with the theme's colors, so this comes first.
2. **Live log pane.** A scrolling list of what kinetube is doing, for example `resolve 4xDzr… ok 7.2s` and `player 1 → append`. The lines are the same events `main.rs` writes to `kinetube.log`. `App` does no I/O, so the lines must reach it as a `Msg`.
3. **VU meter in the Now Playing bar.** mpv's `astats` audio filter measures levels, and kinetube reads them over the IPC socket it already polls. Risks: IINA may not honor the filter, and it needs faster polling while a Video plays, when the CPU is busiest. Check against IINA before building.
4. **Big block-letter clock and title** on the Queue tab, readable from across a room.
5. **Retro thumbnail modes.** Thumbnails drawn as braille dots or ASCII, switched with a key.
6. **Boot splash.** A short boot screen with real checks while Home loads: `yt-dlp ✓ deno ✓ cookies ✓ IINA ✓`.

## TV mode

Every new Player opens fullscreen on an external display, and focus stays in the terminal. One key switches the mode on or off. mpv has `--screen`, `--fs-screen` and `--fs`. IINA takes them as `--mpv-*` flags, but nobody has tested that IINA honors them. Needs a TV connected to test.

## Outside the app

- **Font.** Departure Mono (a free pixel font) or IBM Plex Mono.
- **CRT shader.** Ghostty has GPU shaders for scanlines and screen curvature, and supports Kitty images. It may be too heavy for an old integrated GPU.
