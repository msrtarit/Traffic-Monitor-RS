#![windows_subsystem = "windows"]

use std::path::PathBuf;

fn main() {
    // `--config-dir <folder>` keeps the settings somewhere else.
    let mut args = std::env::args_os().skip(1);
    let mut path = traffic_monitor_rs::config::default_path();
    while let Some(arg) = args.next() {
        if arg == "--config-dir" {
            if let Some(dir) = args.next() {
                path = PathBuf::from(dir).join("config.ini");
            }
        }
    }
    if let Err(message) = traffic_monitor_rs::app::run(path) {
        traffic_monitor_rs::app::show_error(&message);
        std::process::exit(1);
    }
}
