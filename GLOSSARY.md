# Glossary

**Video**: one YouTube upload that can be watched or listened to. Identified by its YouTube video ID.

**Channel**: the YouTube creator that uploaded a Video. A Channel has its own list of Videos and can be searched.

**Feed**: a list of Videos from one source. The Feeds are Home (YouTube's recommendations), Subscriptions, Watch Later, a Search, and a Channel. Every Feed except Search and Channel comes from the signed-in YouTube account.

**Search**: asking YouTube for Videos that match a query. A Search produces a new Feed. A Search inside a Channel only returns that Channel's Videos.

**Filter**: narrowing the Feed on screen by fuzzy-matching typed text against titles and channel names. A Filter never asks YouTube for anything. Compare with Search.

**Details**: the full information about a Video that a Feed does not include: description, upload date, view count. Fetched one Video at a time, as soon as the cursor stops on it. Getting Details does not need the Video's Streams.

**Mode**: how a Video plays. **Watch** plays video and audio. **Listen** plays audio only.

**Stream**: the playable address of a Video in one Mode. A Stream expires after a few hours.

**Prefetch**: looking up a Video's Streams while it is highlighted, before play is pressed, so playback starts without waiting. A Prefetch starts once the cursor rests on a Video. It is cancelled when the cursor rests on another Video, unless a play is waiting for it.

**Player**: one open video player window that kinetube controls. There can be several.

**Active Player**: the Player that play, Queue and transport commands go to. The most recently started Player becomes the Active Player.

**Queue**: the ordered list of Videos in a Player. When one Video ends, the next one starts. Each Player has its own Queue. Not a YouTube playlist: a Queue exists only while its Player is open.

**Now Playing**: the Video the Active Player is on, with its position, length and paused state.

**Theme**: the colors and border style kinetube draws with. **T** switches to the next Theme.

**Layout**: how the screen is divided between the list, the preview and the Log. **L** switches to the next Layout. The Ticker Layout has no preview, so it fetches no thumbnails.

**Look**: the current Theme and Layout together. kinetube remembers the Look between runs.

**Log**: the lines kinetube shows about what it is doing in this run: Feed and Stream lookups with their times, Details fetches, and Player commands. Shown in a pane by every Layout except Classic. Not the same as the debug log file.
