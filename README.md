# kinetube

A full-screen terminal YouTube client. The command is `kine`. It uses your own YouTube account, shows thumbnails, filters as you type, and plays in IINA or mpv with a shared Queue.

## Requirements

- [yt-dlp](https://github.com/yt-dlp/yt-dlp) and [deno](https://deno.com). yt-dlp uses deno to solve YouTube's JavaScript challenge.
- A browser signed in to YouTube. yt-dlp reads its cookies. On macOS with Safari, the terminal app needs Full Disk Access.
- **macOS:** [IINA](https://iina.io) in `/Applications` or `~/Applications`.
- **Linux:** `mpv` on PATH, plus `wl-copy` or `xclip` for copying links. On Arch, `sudo pacman -S --needed mpv yt-dlp deno wl-clipboard`.
- A terminal that can show images (iTerm2, Kitty, WezTerm, or a Sixel terminal). Other terminals show thumbnails as colored blocks.

## Install

```sh
cargo install --path .
kine
```

## Keys

Press `?` inside the app for the full list.

| Key | Action |
|---|---|
| `1`–`6` | Home, Subscriptions, Search, Watch Later, Queue, Channel |
| `/` | Filter the list on screen |
| `s` | Search YouTube (on a Channel tab, search that Channel) |
| `Enter` / `l` | Play / listen (audio only) |
| `a` / `A` | Add to the Queue / add as audio only |
| `P` / `p` | Play in a new player window / switch between players |
| `t` | Play on the Roku TV (Watch only; needs the kinetube app from `roku/` sideloaded) |
| `Space` `n` `←` `→` | Pause, next, seek 10 s |
| `c` | Open the selected video's channel |
| `o` / `y` | Open in browser / copy link |
| `T` / `L` | Next Theme (Classic, Phosphor, Amber, Cyberpunk) / next Layout (Classic, Log strip, Log column, Top band, Ticker). kinetube remembers both. |
| `Q` | Pick the Quality: 1080p, 720p, 480p or 360p. kinetube remembers it, and the playing Video restarts where it is. |
| `q` | Quit. Players keep playing. |

## Settings

| Variable | Default |
|---|---|
| `KINE_BROWSER` | `safari` on macOS, `firefox` elsewhere |
| `KINE_YTDLP` | `~/.local/bin/yt-dlp` if present, else `yt-dlp` |
| `KINE_IMAGES` | detected. Set `iterm`, `kitty`, `sixel` or `blocks` if thumbnails don't show. |

## When something goes wrong

kinetube writes `~/.cache/kinetube/kinetube.log` on every run. It records each lookup's time and error and each player command that failed.

## Known limits

- Getting a video's stream costs about 10 seconds, and 30 or more while another video plays. Most of that is yt-dlp solving YouTube's JavaScript challenge. kinetube starts the lookup when you pause on a video, so Enter is often instant. A Queue addition shows in the Queue tab as "finding stream" until it reaches the player.
- Descriptions and stats load in about a second, from the watch page.
- Account Feeds (Home, Subscriptions) can take 20–30 seconds to load, because yt-dlp fetches several pages.
- Queue entries hold Stream URLs that expire after about 6 hours.

## License

MIT. See `LICENSE`.
