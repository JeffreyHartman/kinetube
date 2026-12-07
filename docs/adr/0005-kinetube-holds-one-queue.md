# 0005: kinetube holds one Queue, and Players play one Video at a time

**Status:** accepted, 2026-12-04. ADR 0007 (accepted, 2026-12-07) replaces its rules for skipping and for playing a Video right away.

## Context

Until now each Player's Queue was mpv's own playlist. kinetube appended to it, and the Queue tab read it back from Now Playing. That caused three problems:

- Closing the IINA window lost the Queue.
- Enter sent `loadfile ... replace`, which empties mpv's playlist. Playing one Video right away wiped the Queue.
- Queue entries kept the Stream from the moment they were added. Entries older than about 6 hours failed to play (ADR 0002).

A TV Player (ADR 0004) has no playlist kinetube can append to, so it needed a Queue outside the Player anyway.

## Decision

kinetube holds one Queue and saves it between runs, the same way it saves the Look. Starting the Queue plays it on the Active Player, one Video at a time. When a Video ends, kinetube looks up a fresh Stream if needed and sends the next one. A Video leaves the Queue when it ends or is skipped. Playing a Video right away does not touch the Queue.

## Considered options

- **One Queue per Player, held by kinetube.** Each Player would keep its own list after it closed. That meant a "closed Player" state, and a way to remove one. One Queue is simpler, and moving the Queue to another Player is just `p`.
- **Keep mpv's playlist for IINA, and hold a Queue only for the TV.** Two Queue designs with different rules for the same keys.

## Consequences

- IINA no longer has the next Video loaded ahead of time. Expect about a second of gap between Queue Videos.
- If `kine` quits, no Player moves on to the next Video. The Queue is still there on the next run.
