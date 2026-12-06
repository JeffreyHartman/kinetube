//! Look up one Video's Streams, as the app does: in the lookup helper, or in
//! the folder build when the helper can't run. Prints which ran and its time.
//!
//!     cargo run --example resolve -- <video id>

use kinetube::ytdlp::{Priority, YtDlp};

#[tokio::main]
async fn main() {
    let id = std::env::args().nth(1).expect("usage: resolve <video id>");
    let y = YtDlp::from_env();
    let started = std::time::Instant::now();
    match y.start_helper().await {
        Ok(v) => println!("helper ready in {:.1}s, yt-dlp {v}", started.elapsed().as_secs_f32()),
        Err(why) => println!("no helper: {why}"),
    }
    let started = std::time::Instant::now();
    let outcome = y.look_up(&id, Priority::Normal).await;
    let secs = started.elapsed().as_secs_f32();
    let via = outcome.via;
    match outcome.result {
        Ok(r) => println!("{via} {secs:.1}s watch={:?}\nlisten={:?}",
            r.watch.iter().map(|w| format!("{}p {}", w.height, &w.url[..60.min(w.url.len())])).collect::<Vec<_>>(), r.listen.map(|s| s[..80.min(s.len())].to_string())),
        Err(e) => println!("{via} {secs:.1}s error: {e:#}"),
    }
}
