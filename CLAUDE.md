# kinetube

The package is `kinetube`; the command it installs is `kine`.

A full-screen terminal YouTube client in Rust. yt-dlp does all YouTube work except two plain HTTP fetches: thumbnails, and Details from the watch page (`docs/adr/0003`). Playback runs in IINA (macOS) or mpv (Linux), controlled over mpv's IPC socket, or on a Roku TV through a small sideloaded app in `roku/`, controlled over ECP (`docs/adr/0004`). It's an early prototype, but every feature in the help screen works.

Use the domain words from `GLOSSARY.md` in code, tests and messages. Filter and Search mean different things there; keep them separate.

## How the code fits together

An Elm-style loop:

- `src/app.rs` is all behavior and does no I/O. `App::update(Msg) -> Vec<Effect>`. Keys, timer ticks and finished lookups go in. Effects come out: "load this Feed", "start a Player", "seek".
- `src/main.rs` is the runtime. It performs each `Effect` (spawns yt-dlp, downloads thumbnails, talks to Players) and sends results back as `Msg`s. Each Player has its own task with a command channel, so commands sent while it is starting wait their turn. One `player_task` drives both kinds of Player through `Connection` (a window over mpv IPC, or a TV over ECP); `Effect::ForgetPlayer` drops its channel so the task ends.
- `src/domain.rs` holds the domain types: Video, Feed, Mode, Quality, `QueueEntry`, `SavedQueue` (the Queue with its Current entry), the Streams of a lookup (`Resolved`), `Play` (what a Player is told to play), and the TV.
- `src/ytdlp.rs` builds yt-dlp arguments, runs yt-dlp, and parses its JSON. `parse_resolved` chooses the Streams; see `docs/adr/0002`. `YtDlp::look_up` runs a Stream lookup in the lookup helper or, when it can't, in the folder build, and says which.
- `src/helper.rs` is the client of the lookup helper (`src/helper.py`, embedded in the binary): one long-lived Python process, started with `kine`, that forks a child per lookup, with request ids and cancel. Its children die with it. `YtDlp::look_up_in_slot` waits for a lookup slot and runs the Race; see `docs/adr/0006`.
- `src/watchpage.rs` gets Details from the watch page HTML in under a second, without the 7–15 s yt-dlp lookup.
- `src/thumbs.rs` downloads thumbnails, picks the terminal image protocol (`thumbs::picker`), and draws iTerm2 thumbnails (`thumbs::Iterm2Image`).
- `src/player.rs` launches Players and speaks the mpv JSON IPC protocol; see `docs/adr/0001`.
- `src/tv.rs` is the TV Player: it finds Rokus (SSDP), starts the kinetube app, sends it commands and reads Now Playing over ECP on port 8060. Its calls block, so `main.rs` runs them in `block_in_place`. `roku/` is the Roku app (BrightScript), reinstalled by hand (steps in a comment on issue #3).
- `src/saved.rs` writes and reads the state files of the Queue, the Quality and the saved TV (and `saved::value`, the `key = value` reader the Look uses too). It never touches the disk; `main.rs` does.
- `src/look.rs` names the Themes and Layouts and reads and writes the saved Look. `src/ui.rs` maps each Theme to its colors (`Palette`) and each Layout to a screen split.
- `src/ui.rs` draws `App` state with ratatui and never changes it. In iTerm2, a thumbnail is the original JPEG, and iTerm2 scales it (`thumbs::Iterm2Image`). Elsewhere thumbnails render through ratatui-image, which detects Kitty or Sixel support and falls back to colored blocks.

Time inside `app.rs` is counted in `Msg::Tick`s (100 ms). Prefetch, Now Playing polling and Stream freshness all count ticks, so tests never sleep.

## Adding a feature

1. Name the behavior with glossary terms. If a new concept appears, add it to `GLOSSARY.md` first.
2. Write a failing test at one of the seams below, then make it pass. One test, then its code, then the next test.
3. New behavior is a new `Msg` arm or key in `app.rs`, plus an `Effect` if it needs I/O. Only `main.rs` performs `Effect`s.
4. Done when `cargo test` passes, `cargo build` shows no warnings, and `cargo install --path .` has put the new build at `~/.cargo/bin/kine`. The user starts `kine` from there, so a change counts as shipped only once it is installed. For changes to yt-dlp or Player code, `cargo run --example smoke` must also pass. It needs network, a YouTube login in the browser and IINA or mpv, so it runs by hand, not in CI. For changes to the TV Player or `roku/`, `cargo run --example tv` must pass on the real TV.

## Test seams

| Seam | File | Catches |
|---|---|---|
| yt-dlp JSON → Videos and Streams | `tests/ytdlp.rs`, `tests/streams.rs` | yt-dlp output changes; regressions to VP9/AV1 or dubbed audio |
| watch page HTML → Details | `tests/watchpage.rs` | YouTube page layout changes |
| `App::update` | `tests/app.rs` | every behavior: keys, tabs, Filter/Search, Prefetch, play/Queue/Players, Channels |
| lookup helper client → Streams | `tests/helper.rs` | protocol mistakes, a missing or dying helper that does not fall back to the folder build, a cancelled Prefetch that keeps running, a lost Race, lookup slots, children outliving the helper; checked against a fake helper script, and the real `helper.py` on a fake `yt_dlp` package, over real pipes |
| mpv IPC | `tests/player.rs` | protocol mistakes, checked against a fake mpv on a real Unix socket |
| TV over ECP | `tests/tv.rs` | wrong ECP paths or parameters (power on, launch with a position, pause, seek, stop), Now Playing misread from `query/media-player`, an exited app; checked against a fake Roku HTTP server on a local port |
| saved state → text → saved state | `tests/saved.rs`, `tests/look.rs` | a Queue, Quality, TV or Look that does not survive a write and read back; a damaged file that fails instead of reading as empty or the default |
| iTerm2 thumbnail → escape sequence | `tests/thumbs.rs` | a malformed image sequence, or ratatui drawing over the image |

Screen drawing and the real yt-dlp and Player processes have no automated tests. Examples cover them by hand:

- `cargo run --example render` draws the main screens with fixture data and prints them as text. Run it after any `ui.rs` change and read the output.
- `cargo run --example smoke` runs real yt-dlp and a real Player: Home, two lookups, start, load in its place, stop and the reported end of the Video.
- `cargo run --example resolve -- <id>` and `--example details -- <id>` run one lookup the way the app does and print the result or the error.
- `cargo run --example tv [-- <id>]` scans for Rokus, starts the kinetube app on the TV, plays one Video, pauses, seeks and prints Now Playing. It turns the TV on, so run it only when nobody is watching.
- `cargo run --example thumbcheck` must run in a real terminal. It prints the detected image protocol and draws one thumbnail.

## Debugging

Read `~/.cache/kinetube/kinetube.log` first. Every run truncates it and then logs each Effect except polls and thumbnails, plus every lookup's time and error, every Player command that failed, and every draw slower than 50 ms. To see the TUI, open it in a new iTerm window with AppleScript (`create window with default profile command ...`) and capture that window with `screencapture -l<window id>`. Send keys to that window's id only, never to the frontmost window.

A kinetube started outside a login shell has a minimal PATH. `ytdlp.rs` adds `~/.local/bin` to yt-dlp's PATH, because without deno every lookup fails with "Requested format is not available".

Fixtures in `tests/fixtures/` are real yt-dlp output and watch page HTML, cut down with `jq`. Build them only from public, neutral videos (the current ones are Lofi Girl), never from a signed-in feed: feeds reveal whose account produced them. In `video_full.json`, the stream URLs are replaced with `https://stream.test/<format_id>`, so tests can tell which format was chosen.

## Hardware target

kinetube must run well on old Intel Macs: dual core, about 7 W, macOS 14 at most, hardware decoding for H.264 and nothing newer. It also runs on Linux.

- Homebrew can't install on these Macs: no Intel bottles, and source builds need full Xcode. Install tools from prebuilt release downloads into `~/.local`.
- One yt-dlp lookup costs about 7 s of CPU, and takes 30 s or more while a video plays. `main.rs` runs at most 2 at once, plus a Race beside a running Prefetch (so 3 at most), and the app runs one Prefetch at a time.
- yt-dlp must be the folder build at `~/.local/opt/yt-dlp`, run through a wrapper at `~/.local/bin/yt-dlp`. Reason: `docs/adr/0002`. Feeds always use it, and Stream lookups do when the helper can't run.
- Stream lookups run in the lookup helper (`src/helper.py`, embedded in `kine`; `docs/adr/0006`) on a venv at `~/.local/opt/kine-helper` (`KINE_HELPER_VENV` overrides it). One-time setup, with Python 3.13 from the python.org installer:

  ```sh
  /Library/Frameworks/Python.framework/Versions/3.13/bin/python3 -m venv ~/.local/opt/kine-helper
  ~/.local/opt/kine-helper/bin/pip install --upgrade pip "yt-dlp[default]"
  ```

  Update it with `pip install --upgrade "yt-dlp[default]"` whenever the folder build is updated; the debug log file shows the helper's yt-dlp version at start. Without the venv, or once the helper is given up (not ready in 20 s, exited, a lookup child died, or no answer in 120 s), lookups use the folder build, and the Log says why once.

On Linux, `Backend::detect` falls back to mpv, and cookies default to Firefox. The folder build exists only for XProtect, so on Linux the distribution's `yt-dlp` and `deno` on PATH work. Make the helper venv with the system Python:

  ```sh
  python3 -m venv ~/.local/opt/kine-helper
  ~/.local/opt/kine-helper/bin/pip install --upgrade pip "yt-dlp[default]"
  ```

To see the TUI on Linux from a herdr pane, split a pane, `herdr pane run` the built `target/debug/kine` in it, and read the screen with `herdr pane read --source visible`. Text capture does not show images: the log line `images: Kitty` says which protocol kinetube picked.

GitHub Actions (`.github/workflows/ci.yml`) builds with `-D warnings` and runs `cargo test` on ubuntu-latest and macos-latest for every pull request.

## Settings

The Look (Theme and Layout) is state, not a setting. `T` and `L` change it, and `main.rs` saves it to `~/.local/state/kinetube/look` (or `$XDG_STATE_HOME/kinetube/look`) and reads it at startup. To add a Theme or Layout, add a variant to `look.rs`, then its `Palette` or screen split in `ui.rs`. The Queue is state too: `App` emits `Effect::SaveQueue` after every change to the Queue or to its Current entry, `main.rs` writes both to `queue` in the same folder, and `saved.rs` holds the file format. So is the Quality: `Q` picks it, `Effect::SaveQuality` saves it to `quality`, and `Resolved::stream` picks the Watch Stream for it. So is the TV: the first `t` scans the network, and `Effect::SaveTv` saves the chosen TV (address and serial number) to `tv`. A saved TV that does not answer is scanned for again.

Settings are environment variables only: `KINE_BROWSER` (cookie source), `KINE_YTDLP` and `KINE_HELPER_VENV` (defaults in `YtDlp::from_env`), and `KINE_IMAGES` (`iterm`, `kitty`, `sixel` or `blocks`; see `thumbs::picker`). iTerm2 answers the Kitty graphics query but draws nothing, so iTerm2 is always forced to its own protocol.

## Agent skills

### Issue tracker

Issues live in GitHub Issues on `JeffreyHartman/kinetube`, run through the `gh` CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

The five default labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: `GLOSSARY.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.

ADRs and glossary edits from a grilling session go straight to `main`, or onto the spec's integration branch when the spec has one. A branch always carries the code its docs describe.
