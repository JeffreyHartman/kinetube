//! End-to-end check against the real yt-dlp and player (needs network, a
//! YouTube login in the browser, and IINA or mpv). Not part of `cargo test`.
//!
//!     cargo run --example smoke
//!
//! Loads Home, resolves two Videos (the second as a Prefetch, under nice),
//! starts a Player in Listen, loads the second Video in its place (kinetube
//! holds the Queue, the Player plays one Video), prints Now Playing, stops
//! the Player and checks that it reports the end of the Video, then closes it
//! (also when a check fails).
//! Between those, it restarts the second Video in Watch at 360p from where it
//! is, as picking a Quality does.

use std::time::{Duration, Instant};
use kinetube::domain::{Feed, Mode, Play, Quality};
use kinetube::player::{self, Backend};
use kinetube::ytdlp::YtDlp;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let y = YtDlp::from_env();
    println!("yt-dlp: {} · cookies from {}", y.bin.display(), y.browser);
    match y.start_helper().await {
        Ok(v) => println!("lookup helper: yt-dlp {v}"),
        Err(why) => println!("no lookup helper, lookups use yt-dlp: {why}"),
    }

    let t = Instant::now();
    let home = y.feed(&Feed::Home).await?;
    println!("Home: {} Videos in {:.1?}", home.len(), t.elapsed());
    // A live stream has no end, so stop cannot report one.
    let home: Vec<_> = home.into_iter().filter(|v| v.duration.is_some()).collect();
    anyhow::ensure!(home.len() >= 2, "Home returned fewer than 2 Videos that are not live");
    for v in home.iter().take(3) {
        println!("  {} · {} · {:?}", v.title, v.channel.as_deref().unwrap_or("?"), v.channel_url);
    }

    let t = Instant::now();
    let (a, b) = tokio::join!(y.resolve(&home[0].id), y.prefetch(&home[1].id));
    let (a, b) = (a?, b?);
    let heights: Vec<u32> = a.watch.iter().map(|w| w.height).collect();
    println!("Resolved 2 in {:.1?}; watch heights: {heights:?}, listen stream: {}",
        t.elapsed(), a.listen.is_some());
    anyhow::ensure!(!b.watch.is_empty(), "the second Video has no Watch Stream");
    println!("  {} chars of description, uploaded {:?}", a.details.description.len(), a.details.upload_date);

    let backend = Backend::detect();
    println!("Player backend: {backend:?}");
    let sock = std::path::PathBuf::from("/tmp/kine-smoke.sock");
    let _quit = QuitOnDrop(sock.clone());
    let t = Instant::now();
    let ipc = player::launch(&backend, &sock, &play(a.listen.as_deref().unwrap(), &home[0].title, Mode::Listen, None)).await?;
    println!("Player up in {:.1?}", t.elapsed());
    let s = ipc.status().await?;
    anyhow::ensure!(s.stream.as_deref() == a.listen.as_deref(), "the first Video is not loaded");
    // A resumed Queue Video starts mid-Video: a third of the way in.
    let start = home[1].duration.map_or(10.0, |d| (d / 3) as f64);
    ipc.load(&play(b.listen.as_deref().unwrap(), &home[1].title, Mode::Listen, Some(start))).await?;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let s = ipc.status().await?;
    println!("Now Playing: {:?} at {:?}/{:?} paused={} ended={}",
        s.title, s.position, s.duration, s.paused, s.ended);
    anyhow::ensure!(s.stream.as_deref() == b.listen.as_deref(), "Load did not replace the Video");
    anyhow::ensure!(!s.ended, "the new Video reports an end already");
    anyhow::ensure!(s.position.is_some_and(|p| p >= start), "Load did not start at {start} s");
    // Picking a Quality restarts the Video at the same position.
    let low = b.stream(Mode::Watch, Quality::P360).unwrap();
    let here = s.position.unwrap();
    ipc.load(&play(low, &home[1].title, Mode::Watch, Some(here))).await?;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let s = ipc.status().await?;
    println!("At 360p: {:?} at {:?}", s.title, s.position);
    anyhow::ensure!(s.stream.as_deref() == Some(low), "the 360p Stream is not loaded");
    anyhow::ensure!(s.position.is_some_and(|p| p >= here), "the 360p Stream did not start at {here} s");
    // Right after a load, an HLS Stream took up to 11 s to report the end
    // (#26), so wait well past that.
    ipc.stop().await?;
    let t = Instant::now();
    let s = loop {
        let s = ipc.status().await?;
        if s.ended || t.elapsed() > Duration::from_secs(30) {
            break s;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    println!("After stop: {:?} paused={} ended={} in {:.1?}", s.title, s.paused, s.ended, t.elapsed());
    anyhow::ensure!(s.ended, "the Player did not report the end of the Video");
    Ok(())
}

/// Quits the Player on this socket when `main` returns, whether a check
/// failed or not.
struct QuitOnDrop(std::path::PathBuf);

impl Drop for QuitOnDrop {
    fn drop(&mut self) {
        use std::io::Write;
        if let Ok(mut s) = std::os::unix::net::UnixStream::connect(&self.0) {
            let _ = s.write_all(b"{\"command\":[\"quit\"]}\n");
        }
    }
}

fn play(stream: &str, title: &str, mode: Mode, start: Option<f64>) -> Play {
    Play { stream: stream.into(), title: title.into(), mode, start }
}
