//! Look up one Video's Streams with yt-dlp, as the app does.
//!
//!     cargo run --example resolve -- <video id>

#[tokio::main]
async fn main() {
    let id = std::env::args().nth(1).expect("usage: resolve <video id>");
    let y = kinetube::ytdlp::YtDlp::from_env();
    let started = std::time::Instant::now();
    match y.resolve(&id).await {
        Ok(r) => println!("{:.1}s watch={:?}\nlisten={:?}", started.elapsed().as_secs_f32(),
            r.watch.iter().map(|w| format!("{}p {}", w.height, &w.url[..60.min(w.url.len())])).collect::<Vec<_>>(), r.listen.map(|s| s[..80.min(s.len())].to_string())),
        Err(e) => println!("{:.1}s error: {e:#}", started.elapsed().as_secs_f32()),
    }
}
