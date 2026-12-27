use embed_manifest::{embed_manifest, manifest::DpiAwareness, new_manifest};

fn main() {
    // The manifest is what allows a transparent child window (Windows 8+
    // compatibility), per-monitor scaling and the modern control style.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest(new_manifest("TrafficMonitorRs").dpi_awareness(DpiAwareness::PerMonitorV2))
            .expect("could not embed the application manifest");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
