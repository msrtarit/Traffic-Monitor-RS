//! Turning readings into the text shown in the taskbar.

use crate::config::{Item, Settings, SpeedUnit};

const KB: f64 = 1024.0;
const MB: f64 = KB * 1024.0;
const GB: f64 = MB * 1024.0;

/// One set of measurements. `None` means "not known yet".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// Bytes per second.
    pub upload: u64,
    /// Bytes per second.
    pub download: u64,
    pub cpu: Option<u8>,
    pub memory: Option<u8>,
    pub memory_used: u64,
    pub memory_total: u64,
    /// The adapter (or adapters) being measured.
    pub adapter: String,
}

/// Formats a speed. Precision drops as the number grows, so the text stays
/// about four digits long.
pub fn speed(bytes: u64, s: &Settings) -> String {
    let b = bytes as f64;
    // The first tier ends at 10 KB; units change at 1000 rather than 1024 so
    // that a four-digit number such as "1010 KB" never appears.
    let (value, decimals, unit) = match s.speed_unit {
        SpeedUnit::Auto if b < 10.0 * KB => (b / KB, 2, 'K'),
        SpeedUnit::Auto if b < 1000.0 * KB => (b / KB, 1, 'K'),
        SpeedUnit::Auto if b < 1000.0 * MB => (b / MB, 2, 'M'),
        SpeedUnit::Auto => (b / GB, 2, 'G'),
        SpeedUnit::Kilobytes if b < 10.0 * KB => (b / KB, 2, 'K'),
        SpeedUnit::Kilobytes => (b / KB, 1, 'K'),
        SpeedUnit::Megabytes => (b / MB, 2, 'M'),
    };
    let decimals = if s.short_units && !(s.speed_unit == SpeedUnit::Auto && unit == 'G') {
        decimals - 1
    } else {
        decimals
    };
    let space = if s.space_before_unit { " " } else { "" };
    let suffix = if s.short_units { "/s" } else { "B/s" };
    format!("{value:.decimals$}{space}{unit}{suffix}")
}

pub fn percent(value: Option<u8>, s: &Settings) -> String {
    let mut text = value.map_or("--".to_string(), |v| v.to_string());
    if s.show_percent {
        text.push_str(if s.space_before_unit { " %" } else { "%" });
    }
    text
}

pub fn value(item: Item, r: &Reading, s: &Settings) -> String {
    match item {
        Item::Upload => speed(r.upload, s),
        Item::Download => speed(r.download, s),
        Item::TotalSpeed => speed(r.upload.saturating_add(r.download), s),
        Item::Cpu => percent(r.cpu, s),
        Item::Memory => percent(r.memory, s),
    }
}

/// Typical widest values. Reserving room for them keeps the layout still while
/// the numbers change.
pub fn width_samples(item: Item, s: &Settings) -> Vec<String> {
    match item {
        Item::Cpu | Item::Memory => vec![percent(Some(100), s)],
        _ => match s.speed_unit {
            SpeedUnit::Auto => vec![speed((888.8 * KB) as u64, s), speed((88.88 * MB) as u64, s)],
            SpeedUnit::Kilobytes => vec![speed((88888.8 * KB) as u64, s)],
            SpeedUnit::Megabytes => vec![speed((88.88 * MB) as u64, s)],
        },
    }
}

/// Multi-line details shown when hovering over the readings.
pub fn tooltip(r: &Reading) -> String {
    let plain = Settings::default();
    let adapter = if r.adapter.is_empty() {
        "No network connection"
    } else {
        &r.adapter
    };
    format!(
        "Upload: {}\r\nDownload: {}\r\nCPU: {}\r\nMemory: {} ({:.1} of {:.1} GB)\r\n{}",
        speed(r.upload, &plain),
        speed(r.download, &plain),
        percent(r.cpu, &plain),
        percent(r.memory, &plain),
        r.memory_used as f64 / GB,
        r.memory_total as f64 / GB,
        adapter
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(edit: impl FnOnce(&mut Settings)) -> Settings {
        let mut s = Settings::default();
        edit(&mut s);
        s
    }

    #[test]
    fn automatic_units() {
        let s = Settings::default();
        let cases = [
            (0, "0.00 KB/s"),
            (768, "0.75 KB/s"),
            (10 * 1024, "10.0 KB/s"),
            (999 * 1024, "999.0 KB/s"),
            (1000 * 1024, "0.98 MB/s"),
            (12 * 1024 * 1024, "12.00 MB/s"),
            (1000 * 1024 * 1024, "0.98 GB/s"),
        ];
        for (bytes, text) in cases {
            assert_eq!(speed(bytes, &s), text);
        }
    }

    #[test]
    fn short_units_drop_one_decimal() {
        let s = settings(|s| s.short_units = true);
        assert_eq!(speed(1536, &s), "1.5 K/s");
        assert_eq!(speed(20 * 1024, &s), "20 K/s");
        assert_eq!(speed(3 * 1024 * 1024, &s), "3.0 M/s");
    }

    #[test]
    fn fixed_units() {
        let kb = settings(|s| s.speed_unit = SpeedUnit::Kilobytes);
        assert_eq!(speed(5 * 1024 * 1024, &kb), "5120.0 KB/s");
        let mb = settings(|s| s.speed_unit = SpeedUnit::Megabytes);
        assert_eq!(speed(512 * 1024, &mb), "0.50 MB/s");
        assert_eq!(speed(2048 * 1024 * 1024, &mb), "2048.00 MB/s");
    }

    #[test]
    fn percent_options() {
        let s = Settings::default();
        assert_eq!(percent(Some(43), &s), "43 %");
        assert_eq!(percent(None, &s), "-- %");
        assert_eq!(percent(Some(7), &settings(|s| s.show_percent = false)), "7");
        let tight = settings(|s| s.space_before_unit = false);
        assert_eq!(percent(Some(7), &tight), "7%");
        assert_eq!(speed(0, &tight), "0.00KB/s");
    }

    #[test]
    fn total_speed_adds_both_directions() {
        let r = Reading {
            upload: 1024,
            download: 2048,
            ..Reading::default()
        };
        assert_eq!(
            value(Item::TotalSpeed, &r, &Settings::default()),
            "3.00 KB/s"
        );
        let r = Reading {
            upload: u64::MAX,
            download: 1,
            ..Reading::default()
        };
        value(Item::TotalSpeed, &r, &Settings::default());
    }

    #[test]
    fn samples_are_at_least_as_long_as_everyday_values() {
        let s = Settings::default();
        let longest = width_samples(Item::Download, &s)
            .iter()
            .map(|t| t.len())
            .max()
            .unwrap();
        for bytes in [0, 5_000, 500_000, 50_000_000] {
            assert!(speed(bytes, &s).len() <= longest);
        }
    }
}
