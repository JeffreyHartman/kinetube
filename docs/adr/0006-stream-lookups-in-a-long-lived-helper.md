# 0006: Stream lookups run in a long-lived yt-dlp helper

**Status:** proposed, 2026-12-05 (issue #12)

## Context

On the target Mac, about 1.3 s of every Stream lookup is Python starting and importing yt-dlp, before any network call. The folder build (ADR 0002) is a frozen PyInstaller app and cannot run a script of ours, so it cannot stay open between lookups.

## Decision

kinetube runs a small Python helper for the whole `kine` run. It ships inside the `kine` binary and runs on a venv at `~/.local/opt/kine-helper` (python.org Python, `pip install "yt-dlp[default]"`). The helper imports `yt_dlp` and reads the browser cookies once. For each lookup it forks a child, which runs the extraction and writes the `-J` JSON back over stdout. kinetube sends a Video ID and a priority over stdin.

- **Priority.** A Prefetch child runs at nice 10. When a play waits for a running Prefetch, the helper forks a second child at normal priority for the same Video. The first answer wins and the helper kills the other. macOS does not let an unprivileged process renice back to 0, so promotion is not an option.
- **Cookies.** The parent re-reads the browser after each lookup ends, off the play path, so the next child has current cookies.
- **Player cache.** The helper turns on yt-dlp's preprocessed player cache (`EJSBaseJCP._ENABLE_PREPROCESSED_PLAYER_CACHE`). yt-dlp ships it off because each file is about 4 MB and it never deletes old ones. The helper keeps only the newest file in `challenge-solver` at start.
- **Clients.** Lookups ask only `web_embedded` (H.264 HLS for Watch) and `tv_samsung` (format 18 and audio for Listen). One lookup still covers both Modes. If `web_embedded` refuses an embed-disabled Video, the lookup runs again with the default clients.
- **Fallback.** If the venv is missing or the helper dies, each lookup runs the folder build as before. Feed loads keep using the folder build.

## Considered options

- **One `YoutubeDL` in threads.** yt-dlp is not written to be thread-safe, and the target Mac runs 2 lookups at once.
- **Cancel the Prefetch and restart at normal priority.** Throws away the work already done. Racing a second child is never slower.
- **One lookup per Mode.** Saves one more API call on Watch, but switching Mode, or a TV Player after a Listen Prefetch, would then cost a whole lookup.
- **A warm deno process** (a JS challenge provider plugin). Not measured, and tied to yt-dlp's plugin API. Left for a later issue.

## Consequences

- Two copies of yt-dlp to update: the folder build and the venv. The helper logs its yt-dlp version at start.
- The fork model is unproven on macOS. The first step is to measure a forked child's lookup time against the issue's numbers.
