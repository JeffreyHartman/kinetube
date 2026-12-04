# 0003: Details come from the watch page, not from yt-dlp

**Status:** accepted, 2026-12-03

## Context

Details (description, views, likes, upload date, Channel) came from the same yt-dlp lookup as the Streams. That lookup solves YouTube's JavaScript challenge and costs 7–15 s on an older dual-core Intel Mac, and 30 s or more while a video plays. "Loading details…" showed for that whole time on every Video.

Alternatives measured on 2026-12-03:

- yt-dlp with `--extractor-args youtube:player_skip=js` skips the challenge. YouTube rejected most of these requests ("The page needs to be reloaded", "This video is unavailable").
- yt-dlp with a single client (`player_client=web_safari`) still took about 12 s.
- A plain GET of `https://www.youtube.com/watch?v=ID` took 0.6–0.9 s. The page embeds `ytInitialPlayerResponse`, which holds all the Details. No cookies are needed.

## Decision

`watchpage.rs` fetches the watch page and parses Details from it. The app fetches Details 200 ms after the cursor stops, which is earlier than the Stream Prefetch. Streams still come only from yt-dlp. If the page fetch fails (age-restricted or member-only Videos, a bot check), the Details from the Stream lookup are shown instead.

## Consequences

- kinetube now has YouTube code outside yt-dlp. When YouTube changes the page, `tests/watchpage.rs` won't catch it, because its fixture is a saved page. The symptom is Details that load only after the slower Stream lookup. `cargo run --example details -- <id>` shows the error.
- The like count is found by searching for the `"likeCount":` key, not by its path in the JSON. The path moves often.
- These page requests carry no cookies, so YouTube does not tie them to the signed-in account.
