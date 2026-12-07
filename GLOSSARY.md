# Glossary

**Video**: one YouTube upload that can be watched or listened to. Identified by its YouTube video ID.

**Channel**: the YouTube creator that uploaded a Video. A Channel has its own list of Videos and can be searched.

**Feed**: a list of Videos from one source. The Feeds are Home (YouTube's recommendations), Subscriptions, Watch Later, a Search, and a Channel. Every Feed except Search and Channel comes from the signed-in YouTube account.

**Search**: asking YouTube for Videos that match a query. A Search produces a new Feed. A Search inside a Channel only returns that Channel's Videos.

**Filter**: narrowing the Feed on screen by fuzzy-matching typed text against titles and channel names. A Filter never asks YouTube for anything. Compare with Search.

**Details**: the full information about a Video that a Feed does not include: description, upload date, view count. Fetched one Video at a time, as soon as the cursor stops on it. Getting Details does not need the Video's Streams.

**Mode**: how a Video plays. **Watch** plays video and audio. **Listen** plays audio only.

**Quality**: the tallest picture kinetube asks for in Watch, such as 1080p or 720p. One Quality covers every Player, and kinetube remembers it between runs. If a Video tops out lower, kinetube plays the tallest picture the Video has.

**Quality picker**: the list of Qualities that **Q** opens. Picking one restarts the Video on the Active Player at the same position, in the new Quality.

**Stream**: the playable address of a Video in one Mode. A Stream expires after a few hours.

**Prefetch**: looking up a Video's Streams before play is pressed, so playback starts without waiting. A Prefetch starts once the cursor rests on a Video. It is cancelled when the cursor rests on another Video, unless a play is waiting for it or the Video is in the Queue. When no lookup runs, every Queue entry without a fresh Stream is Prefetched too, one at a time, from the Current entry downwards and then the rows above it. Only one Prefetch runs at a time. A Prefetch runs at low CPU priority, so a play that waits for a running one starts a Race.

**Race**: a play lookup started beside a running Prefetch of the same Video, at normal priority, because the play waits for it. The first successful answer plays, and the other lookup is cancelled. A play that waits for a Prefetch still waiting its turn takes its place instead, at normal priority.

**Lookup helper**: the process that runs Stream lookups for the whole kinetube run, with yt-dlp already loaded and the cookies already read. When it can't start, exits, or one of its lookups dies or hangs, lookups use the separate yt-dlp (the folder build) for the rest of the run. Feeds always use the folder build.

**Player**: one video player that kinetube controls: a window on this computer, or a TV. There can be several. A Player plays one Video at a time and keeps no list of its own. Closing a Player loses nothing.

**Roku**: a Roku device on the home network, as a scan finds it. Messages about a scan say Roku, because a Roku is not a TV to kinetube until it has the kinetube app.

**TV**: a Roku with the kinetube app installed (developer mode on). Only a TV can run a TV Player. A Roku without the app shows why: "developer mode off", "ECP set to Limited", or "kinetube app not installed" when developer mode is on but the app is gone (a Roku OS update can remove it).

**TV Player**: a Player on a TV on the home network. It plays only Watch. When kinetube quits, the TV finishes the Video it is on and plays nothing after it.

**Saved TV**: the TV that **t** plays on. kinetube remembers it between runs, by address and serial number. The first **t**, or a Saved TV that does not answer, scans the home network for one.

**TV list**: the Rokus a scan found, which **t** shows while a TV Player runs. Picking a TV makes it the Saved TV, and the Video on the old TV continues on the new one at its position.

**Active Player**: the Player that play, Queue and transport commands go to. The most recently started Player becomes the Active Player.

**Queue**: the ordered list of Videos to watch, kept between runs. kinetube has one Queue, and it never holds the same Video twice. Starting the Queue plays its Current entry on the Active Player. When that Video ends, the next row becomes the Current entry and plays. After the last row the Queue stops; it does not start again from the top. A Video leaves the Queue when it ends, and a Video stopped within its last 30 seconds counts as ended. Playing the Video that plays again does not interrupt it: within its last 30 seconds it starts again from the beginning and keeps its entry. A skipped or interrupted Video stays in the Queue with its Resume position, to come back to later. Playing a Video puts it in the Queue at the Current entry, and the entry that was there moves down one. If the Queue was stopped, it stops again after that Video, unless a Video was added meanwhile. Adding a Video puts it at the bottom, and if nothing plays, the Queue starts. The Queue tab shows how much of each Video was played, out of its length. Not a YouTube playlist.

**Current entry**: the Queue entry that is playing, or that plays next when the Queue starts. The rows above it are Videos skipped or left unfinished; the rows below it come next. Playing a Queue entry makes it the Current entry where it stands, and no row moves. Skipping makes the next row the Current entry. The Current entry stays with its Video when rows are moved, and removing it makes the next row the Current entry. After the Queue plays or skips past its last row, the Current entry sits past the last row: no row is marked, and the next Video added becomes the Current entry. It is kept between runs with the Queue.

**Resume position**: where a Queue Video stopped before its end, kept with its Queue entry and saved with the Queue. It is taken from Now Playing when the Video is interrupted: by playing another Video, by skipping it, by a Player that closes, or by quitting kinetube. The next play of that entry starts there.

**Now Playing**: the Video the Active Player is on, with its position, length and paused state.

**Theme**: the colors and border style kinetube draws with. **T** switches to the next Theme.

**Layout**: how the screen is divided between the list, the preview and the Log. **L** switches to the next Layout. The Ticker Layout has no preview, so it fetches no thumbnails.

**Look**: the current Theme and Layout together. kinetube remembers the Look between runs.

**Log**: the lines kinetube shows about what it is doing in this run: Feed and Stream lookups with their times, Details fetches, and Player commands. Shown in a pane by every Layout except Classic. Not the same as the debug log file.
