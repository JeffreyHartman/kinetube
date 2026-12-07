# 0007: The Queue keeps a Current entry, and skipped Videos stay in it

**Status:** accepted, 2026-12-07. Replaces two rules of ADR 0005: "A Video leaves the Queue when it ends or is skipped" and "Playing a Video right away does not touch the Queue".

## Context

Under ADR 0005, Enter played a Video right away outside the Queue. Adding Videos with `a` afterwards felt wrong, because the Video on screen was not in the Queue (#13). Skipping with `n` removed the entry, so a Video skipped to come back to later was gone. Interrupted Videos stayed, so a half-watched Video from hours earlier sat at the top of the Queue and played next.

## Decision

The Queue follows youtube.com's queue: a list with a marker on the Video that plays, the Current entry.

- Playing a Video puts it in the Queue at the Current entry. The entry that was there moves down one and keeps its Resume position.
- Playing a Queue row moves the Current entry to that row. No row moves.
- Skipping moves the Current entry to the next row. The skipped entry stays.
- A Video leaves the Queue only when it ends. A stop within its last 30 seconds counts as the end, so an end screen leaves no stragglers.
- If the Queue was stopped, it stops again after the played Video, unless a Video was added meanwhile.
- The Current entry is saved with the Queue. The Queue never holds the same Video twice.

## Considered options

- **Spotify and Apple Music: playing a row in the middle drops the rows above it into a history.** This loses skipped Videos, the thing the user wants to come back to.
- **Enter inserts at row 1, not at the Current entry.** Once rows above the Current entry exist, the Video after the inserted one would be an old skipped entry, not the one that was interrupted.
- **Keep finished Videos in the Queue, as youtube.com does.** Every finished Video would pile up above the Current entry until the Queue was cleared.
- **A Now Playing row above the Queue, with Enter leaving the Queue alone.** It keeps two kinds of "what plays", which is the split that made `a` after Enter feel wrong.

## Consequences

- Rows above the Current entry grow as Videos are skipped. They leave only with `d`, `C`, or by being played to the end.
- Enter with the Queue stopped still adds to the Queue. A Video played once and abandoned halfway stays as an entry.
