//! Fetch one Video's Details from its watch page, as the app does.
//!
//!     cargo run --example details -- <video id>

fn main() {
    let id = std::env::args().nth(1).expect("usage: details <video id>");
    let started = std::time::Instant::now();
    match kinetube::watchpage::fetch(&id) {
        Ok(d) => println!("{:.2}s {d:#?}", started.elapsed().as_secs_f32()),
        Err(e) => println!("{:.2}s error: {e:#}", started.elapsed().as_secs_f32()),
    }
}
