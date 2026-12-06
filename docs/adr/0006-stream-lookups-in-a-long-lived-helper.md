# 0006: Stream lookups run in a long-lived yt-dlp helper

**Status:** accepted, 2026-12-05 (issue #12, built in spec #15)

## Context

On the target Mac, about 1.3 s of every Stream lookup is Python starting and importing yt-dlp, before any network call. The folder build (ADR 0002) is a frozen PyInstaller app and cannot run a script of ours, so it cannot stay open between lookups.

## Decision

kinetube runs a small Python helper for the whole `kine` run, started when `kine` starts, not at the first lookup. The script (`src/helper.py`) ships inside the `kine` binary and is passed to the venv's Python with `python -I -c <script>`. The venv is at `~/.local/opt/kine-helper` (python.org Python, `pip install "yt-dlp[default]"`; `KINE_HELPER_VENV` names another). The helper imports `yt_dlp` and reads the browser cookies once. For each lookup it forks a child, which runs the extraction and hands the `-J` JSON back to the helper, which passes it on over stdout. kinetube sends a Video ID, a priority and the clients over stdin (protocol in `src/helper.rs`). The helper parent stays single-threaded, so forking it is safe.

- **Priority and the Race.** A Prefetch child runs at nice 10. When a play waits for a Prefetch that already holds a lookup slot, kinetube starts a second lookup at normal priority for the same Video beside it, without waiting for a slot (a Race). The first *successful* answer wins, and kinetube cancels the other, so the helper kills its child. If the first answer is an error, kinetube waits for the other; the Race fails only if both do. A Race can make 3 lookups run at once, one more than `main.rs`'s 2 slots. A Prefetch still waiting for a slot is not raced: it becomes the play lookup, at normal priority, in its place in the queue. macOS does not let an unprivileged process renice back to 0, so promotion of a running child is not an option. The folder build races the same way.
- **Cookies.** After each lookup child ends, answered or cancelled, the helper forks a child at nice 10 that reads the browser cookies again and hands them back; the helper swaps them in for the next lookup. No lookup waits for the read. A failed read keeps the old cookies.
- **Player cache.** The helper turns on yt-dlp's preprocessed player cache (`EJSBaseJCP._ENABLE_PREPROCESSED_PLAYER_CACHE`). yt-dlp ships it off because each file is about 4 MB and it never deletes old ones. When the helper has started, kinetube deletes every cached player in `challenge-solver` but the newest (files named `player,3A…`; yt-dlp's other files there stay). The helper also notes each lookup's JS challenge time. Both fail soft if yt-dlp renames them.
- **Clients.** Lookups ask only `web_embedded` (H.264 HLS for Watch) and `tv_samsung` (format 18 and audio for Listen). One lookup still covers both Modes. If `web_embedded` refuses an embed-disabled Video, the lookup runs again with the default clients. The other lookup options come from one list in kinetube (`ytdlp::LOOKUP_OPTIONS`), passed to the folder build and the helper alike.
- **Log.** `main.rs` is the only writer of the debug log file. The helper sends its notes (cookie reads, JS challenge times) over the protocol.
- **Fallback.** kinetube gives up on the helper for the rest of the run, and each lookup runs the folder build as before, when the venv is missing, the helper is not ready within 20 s, it exits, a lookup child dies without an answer (a signal, or an exit not caused by a cancel), or a lookup has no answer within 120 s. The Log says why once. Feed loads keep using the folder build.
- **Children die with the helper.** Each child is in its own process group (so a cancel kills deno too) and watches a pipe only the helper holds open. When the helper ends, however it ends (closed by `kine`, killed at quit, a crash), every child kills its process group.

## Considered options

- **One `YoutubeDL` in threads.** yt-dlp is not written to be thread-safe, and the target Mac runs 2 lookups at once.
- **Cancel the running Prefetch and restart at normal priority.** Throws away the work already done. Racing a second lookup is never slower.
- **The helper runs the Race.** kinetube already holds both lookups and can cancel either, and the folder build needs the same Race, so kinetube runs it.
- **Read the cookies again in the parent, or in a thread.** A read in the parent blocks a lookup asked meanwhile; a thread makes the parent multi-threaded, and a fork of it may deadlock.
- **One lookup per Mode.** Saves one more API call on Watch, but switching Mode, or a TV Player after a Listen Prefetch, would then cost a whole lookup.
- **A warm deno process** (a JS challenge provider plugin). Not measured, and tied to yt-dlp's plugin API. Left for a later issue.

## Consequences

- Two copies of yt-dlp to update: the folder build and the venv. The helper logs its yt-dlp version at start.
- A forked child's lookup measured 4.5 s against the folder build's 6.1 s idle, and 5.3 s against 7.1 s while a Video plays (issue #15).
