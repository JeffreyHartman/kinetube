//! Hand-run check of the TV Player on a real Roku TV (needs the TV on the
//! same network, developer mode, ECP set to Enabled, and the kinetube app
//! from `roku/` sideloaded; see the reinstall steps on issue #3). Not part
//! of `cargo test`. It turns the TV on and plays on it.
//!
//!     cargo run --example tv [-- <video id>]
//!
//! Scans the network for Rokus, starts the kinetube app on the first one
//! that has it with one Video 30 s in, pauses, resumes, seeks, and prints
//! Now Playing after each step. Then it stops the Video; the app stays open
//! on a black screen.

use kinetube::domain::{Mode, Play, Quality};
use kinetube::player::Status;
use kinetube::tv::{self, TvPlayer};
use kinetube::ytdlp::YtDlp;
use std::time::{Duration, Instant};

/// Lofi Girl, "1 A.M Study Session": public, neutral, about an hour long.
const DEFAULT_VIDEO: &str = "lTRiuFIWV54";

fn show(what: &str, s: &Status) {
    let at = |x: Option<f64>| x.map(|v| format!("{v:.1}s")).unwrap_or_else(|| "--".into());
    println!(
        "  {what:<14} {} / {}  paused={} ended={} stopped={}",
        at(s.position),
        at(s.duration),
        s.paused,
        s.ended,
        s.stopped
    );
}

/// Poll Now Playing until `ok` holds, for up to `secs`.
fn wait_for(tvp: &mut TvPlayer, what: &str, secs: u64, ok: impl Fn(&Status) -> bool) -> anyhow::Result<Status> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let s = tvp.status()?;
        if ok(&s) {
            show(what, &s);
            return Ok(s);
        }
        if Instant::now() >= deadline {
            show(what, &s);
            anyhow::bail!("{what}: not reached within {secs}s");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let id = std::env::args().nth(1).unwrap_or_else(|| DEFAULT_VIDEO.into());

    let t = Instant::now();
    let found = tokio::task::spawn_blocking(|| tv::discover(Duration::from_secs(3))).await?;
    println!("Scan: {} Roku(s) in {:.1?}", found.len(), t.elapsed());
    for f in &found {
        let app = if f.has_app { "kinetube app installed" } else { "developer mode off" };
        println!("  {} at {} (serial {}): {app}", f.name, f.tv.address, f.tv.serial);
    }
    let Some(chosen) = found.iter().find(|f| f.has_app) else {
        anyhow::bail!("No Roku with the kinetube app answered");
    };

    let y = YtDlp::from_env();
    let t = Instant::now();
    let r = y.resolve(&id).await?;
    let stream = r.stream(Mode::Watch, Quality::P1080).ok_or_else(|| anyhow::anyhow!("no Watch Stream"))?;
    let heights: Vec<u32> = r.watch.iter().map(|w| w.height).collect();
    println!("Resolved {id} in {:.1?}; Watch heights {heights:?}", t.elapsed());

    let (tv, stream) = (chosen.tv.clone(), stream.to_string());
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let mut tvp = TvPlayer::connect(&tv)?;
        let t = Instant::now();
        tvp.start(&Play { stream, title: "kinetube tv example".into(), mode: Mode::Watch, start: Some(30.0) })?;
        println!("Started the app on {} in {:.1?}", tv.address, t.elapsed());
        let s = wait_for(&mut tvp, "playing", 30, |s| !s.paused && s.position.is_some_and(|p| p >= 30.0))?;
        anyhow::ensure!(s.duration.is_some(), "the TV reports no length");

        tvp.toggle_pause()?;
        let paused = wait_for(&mut tvp, "paused", 10, |s| s.paused)?;
        std::thread::sleep(Duration::from_secs(2));
        let still = tvp.status()?;
        anyhow::ensure!(
            still.position.unwrap_or(0.0) - paused.position.unwrap_or(0.0) < 1.0,
            "the position moved while paused"
        );
        tvp.toggle_pause()?;
        let resumed = wait_for(&mut tvp, "resumed", 10, |s| !s.paused)?;

        let before = resumed.position.unwrap_or(0.0);
        tvp.seek(60.0)?;
        wait_for(&mut tvp, "seeked +60s", 20, |s| !s.paused && s.position.is_some_and(|p| p >= before + 55.0))?;

        tvp.stop()?;
        let s = tvp.status()?;
        show("stopped", &s);
        anyhow::ensure!(!s.stopped, "the app should stay open after stop");
        println!("TV ok");
        Ok(())
    })
    .await?
}
