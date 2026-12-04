//! End-to-end check against the real yt-dlp and player (needs network, a
//! YouTube login in the browser, and IINA or mpv). Not part of `cargo test`.
//!
//!     cargo run --example smoke
//!
//! Loads Home, resolves two Videos (the second as a Prefetch, under nice), starts a Player in Listen mode, queues the
//! second Video, prints Now Playing, then closes the Player.

use std::time::{Duration, Instant};
use kinetube::domain::{Feed, Mode};
use kinetube::player::{self, Backend, Placement};
use kinetube::ytdlp::YtDlp;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let y = YtDlp::from_env();
    println!("yt-dlp: {} · cookies from {} · max {}p", y.bin.display(), y.browser, y.max_height);

    let t = Instant::now();
    let home = y.feed(&Feed::Home).await?;
    println!("Home: {} Videos in {:.1?}", home.len(), t.elapsed());
    anyhow::ensure!(home.len() >= 2, "Home returned fewer than 2 Videos");
    for v in home.iter().take(3) {
        println!("  {} · {} · {:?}", v.title, v.channel.as_deref().unwrap_or("?"), v.channel_url);
    }

    let t = Instant::now();
    let (a, b) = tokio::join!(y.resolve(&home[0].id), y.prefetch(&home[1].id));
    let (a, b) = (a?, b?);
    println!("Resolved 2 in {:.1?}; watch stream: {}, listen stream: {}",
        t.elapsed(), a.watch.is_some(), a.listen.is_some());
    println!("  {} chars of description, uploaded {:?}", a.details.description.len(), a.details.upload_date);

    let backend = Backend::detect();
    println!("Player backend: {backend:?}");
    let sock = std::path::PathBuf::from("/tmp/kine-smoke.sock");
    let t = Instant::now();
    let ipc = player::launch(&backend, &sock, a.listen.as_deref().unwrap(), &home[0].title, Mode::Listen).await?;
    println!("Player up in {:.1?}", t.elapsed());
    ipc.load(b.listen.as_deref().unwrap(), &home[1].title, Mode::Listen, Placement::Queue).await?;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let s = ipc.status().await?;
    println!("Now Playing: {:?} at {:?}/{:?} paused={} queue={:?} pos={:?}",
        s.title, s.position, s.duration, s.paused, s.queue, s.queue_pos);
    ipc.next().await?;
    tokio::time::sleep(Duration::from_secs(3)).await;
    println!("After next: {:?}", ipc.status().await?.title);
    let _ = std::process::Command::new("sh")
        .arg("-c")
        .arg("echo '{\"command\":[\"quit\"]}' | nc -U -w 1 /tmp/kine-smoke.sock")
        .output();
    Ok(())
}
