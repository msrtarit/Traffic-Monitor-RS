//! Prints readings to the console, for comparison with other tools.
//! Usage: cargo run --release --example readings -- [count]

use std::{thread::sleep, time::Duration};
use traffic_monitor_rs::{config::Connection, sampler::Sampler};

fn main() {
    let count = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(10);
    let mut sampler = Sampler::new();
    println!("upload_bps,download_bps,cpu,memory,adapter");
    sampler.read(&Connection::Auto);
    for _ in 0..count {
        sleep(Duration::from_secs(1));
        let (r, _) = sampler.read(&Connection::Auto);
        println!(
            "{},{},{},{},{}",
            r.upload,
            r.download,
            r.cpu.map_or(-1, i32::from),
            r.memory.map_or(-1, i32::from),
            r.adapter
        );
    }
}
