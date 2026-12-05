# Glossary

**Video**: one YouTube upload that can be watched or listened to. Identified by its YouTube video ID.

**Channel**: the YouTube creator that uploaded a Video. A Channel has its own list of Videos and can be searched.

**Feed**: a list of Videos from one source. The Feeds are Home (YouTube's recommendations), Subscriptions, Watch Later, a Search, and a Channel. Every Feed except Search and Channel comes from the signed-in YouTube account.

**Search**: asking YouTube for Videos that match a query. A Search produces a new Feed. A Search inside a Channel only returns that Channel's Videos.

**Filter**: narrowing the Feed on screen by fuzzy-matching typed text against titles and channel names. A Filter never asks YouTube for anything. Compare with Search.

**Details**: the full information about a Video that a Feed does not include: description, upload date, view count. Fetched one Video at a time, as soon as the cursor stops on it. Getting Details does not need the Video's Streams.

**Mode**: how a Video plays. **Watch** plays video and audio. **Listen** plays audio only.

**Quality**: the tallest picture kinetube asks for in Watch, such as 1080p or 720p. One Quality covers every Player, and kinetube remembers it between runs. If a Video tops out lower, kinetube plays the tallest picture the Video has.

**Stream**: the playable address of a Video in one Mode. A Stream expires after a few hours.

**Prefetch**: looking up a Video's Streams while it is highlighted, before play is pressed, so playback starts without waiting. A Prefetch starts once the cursor rests on a Video. It is cancelled when the cursor rests on another Video, unless a play is waiting for it.

**Player**: one video player that kinetube controls: a window on this computer, or a TV. There can be several. A Player plays one Video at a time and keeps no list of its own. Closing a Player loses nothing.

**TV Player**: a Player on a TV on the home network. When kinetube quits, the TV finishes the Video it is on and plays nothing after it.

**Active Player**: the Player that play, Queue and transport commands go to. The most recently started Player becomes the Active Player.

**Queue**: the ordered list of Videos still to watch. kinetube has one Queue, kept between runs. Starting the Queue plays it on the Active Player, and when one Video ends, the next one starts. A Video leaves the Queue when it ends or is skipped. A half-watched Video resumes where it stopped. Playing a Video right away does not change the Queue; when that Video ends, the Queue continues if it was playing. Not a YouTube playlist.

**Now Playing**: the Video the Active Player is on, with its position, length and paused state.

**Theme**: the colors and border style kinetube draws with. **T** switches to the next Theme.

**Layout**: how the screen is divided between the list, the preview and the Log. **L** switches to the next Layout. The Ticker Layout has no preview, so it fetches no thumbnails.

**Look**: the current Theme and Layout together. kinetube remembers the Look between runs.

**Log**: the lines kinetube shows about what it is doing in this run: Feed and Stream lookups with their times, Details fetches, and Player commands. Shown in a pane by every Layout except Classic. Not the same as the debug log file.
