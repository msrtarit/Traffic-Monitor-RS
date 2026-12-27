//! User settings and the small `key = value` file they are stored in.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Something that can be shown in the taskbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Upload,
    Download,
    Cpu,
    Memory,
    TotalSpeed,
}

impl Item {
    /// Every item, in display order.
    pub const ALL: [Item; 5] = [
        Item::Upload,
        Item::Download,
        Item::Cpu,
        Item::Memory,
        Item::TotalSpeed,
    ];

    /// Name used in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Item::Upload => "upload",
            Item::Download => "download",
            Item::Cpu => "cpu",
            Item::Memory => "memory",
            Item::TotalSpeed => "total_speed",
        }
    }

    /// Text drawn in front of the value.
    pub fn label(self) -> &'static str {
        match self {
            Item::Upload => "↑: ",
            Item::Download => "↓: ",
            Item::Cpu => "CPU: ",
            Item::Memory => "MEM: ",
            Item::TotalSpeed => "↑↓: ",
        }
    }

    /// Name used in the menu and the settings window.
    pub fn title(self) -> &'static str {
        match self {
            Item::Upload => "Upload speed",
            Item::Download => "Download speed",
            Item::Cpu => "CPU use",
            Item::Memory => "Memory use",
            Item::TotalSpeed => "Total speed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeedUnit {
    Auto,
    Kilobytes,
    Megabytes,
}

/// Which network adapter to measure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Connection {
    /// The adapter Windows currently uses to reach the internet.
    Auto,
    /// The sum of all physical adapters.
    All,
    /// One adapter, by its description.
    Named(String),
}

pub const INTERVALS_MS: [u32; 4] = [500, 1000, 2000, 5000];
pub const FONT_SIZES: std::ops::RangeInclusive<i32> = 6..=24;
pub const OFFSETS: std::ops::RangeInclusive<i32> = -4000..=4000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    items: [bool; Item::ALL.len()],
    pub side: Side,
    /// Extra horizontal shift, in 96-dpi pixels.
    pub offset: i32,
    pub single_row: bool,
    pub right_align: bool,
    pub font_name: String,
    /// Font size in points.
    pub font_size: i32,
    pub bold: bool,
    /// `0xRRGGBB`, or `None` to follow the light or dark taskbar.
    pub text_color: Option<u32>,
    pub speed_unit: SpeedUnit,
    pub short_units: bool,
    pub show_percent: bool,
    pub space_before_unit: bool,
    pub connection: Connection,
    pub interval_ms: u32,
    pub tray_icon: bool,
    pub tooltip: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            items: [true, true, true, true, false],
            side: Side::Left,
            offset: 0,
            single_row: false,
            right_align: false,
            font_name: "Segoe UI".into(),
            font_size: 9,
            bold: false,
            text_color: None,
            speed_unit: SpeedUnit::Auto,
            short_units: false,
            show_percent: true,
            space_before_unit: true,
            connection: Connection::Auto,
            interval_ms: 1000,
            tray_icon: true,
            tooltip: true,
        }
    }
}

impl Settings {
    pub fn shows(&self, item: Item) -> bool {
        self.items[item as usize]
    }

    /// Shows or hides an item. The last visible item cannot be hidden, because
    /// that would leave nothing in the taskbar to right-click.
    pub fn set_shown(&mut self, item: Item, shown: bool) {
        let before = self.items;
        self.items[item as usize] = shown;
        if !self.items.contains(&true) {
            self.items = before;
        }
    }

    pub fn visible_items(&self) -> Vec<Item> {
        Item::ALL.into_iter().filter(|i| self.shows(*i)).collect()
    }

    /// Reads settings from text. Unknown keys and invalid values are ignored,
    /// so a damaged file never stops the program from starting.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            s.apply(key.trim(), value.trim());
        }
        s
    }

    fn apply(&mut self, key: &str, value: &str) {
        fn flag(target: &mut bool, value: &str) {
            match value {
                "true" => *target = true,
                "false" => *target = false,
                _ => {}
            }
        }
        match key {
            "items" => {
                let items = Item::ALL.map(|i| value.split(',').any(|v| v.trim() == i.key()));
                if items.contains(&true) {
                    self.items = items;
                }
            }
            "side" => match value {
                "left" => self.side = Side::Left,
                "right" => self.side = Side::Right,
                _ => {}
            },
            "offset" => {
                if let Ok(v) = value.parse::<i32>() {
                    self.offset = v.clamp(*OFFSETS.start(), *OFFSETS.end());
                }
            }
            "single_row" => flag(&mut self.single_row, value),
            "right_align" => flag(&mut self.right_align, value),
            "font_name" => {
                // LOGFONT holds at most 31 UTF-16 units.
                if !value.is_empty() && value.encode_utf16().count() <= 31 {
                    self.font_name = value.into();
                }
            }
            "font_size" => {
                if let Ok(v) = value.parse::<i32>() {
                    self.font_size = v.clamp(*FONT_SIZES.start(), *FONT_SIZES.end());
                }
            }
            "bold" => flag(&mut self.bold, value),
            "text_color" => {
                if value == "auto" {
                    self.text_color = None;
                } else if let Some(hex) = value.strip_prefix('#').filter(|h| h.len() == 6) {
                    if let Ok(v) = u32::from_str_radix(hex, 16) {
                        self.text_color = Some(v);
                    }
                }
            }
            "speed_unit" => match value {
                "auto" => self.speed_unit = SpeedUnit::Auto,
                "kb" => self.speed_unit = SpeedUnit::Kilobytes,
                "mb" => self.speed_unit = SpeedUnit::Megabytes,
                _ => {}
            },
            "short_units" => flag(&mut self.short_units, value),
            "show_percent" => flag(&mut self.show_percent, value),
            "space_before_unit" => flag(&mut self.space_before_unit, value),
            "connection" => {
                self.connection = match value {
                    "" | "auto" => Connection::Auto,
                    "all" => Connection::All,
                    _ => Connection::Named(value.strip_prefix("name:").unwrap_or(value).into()),
                }
            }
            "interval_ms" => {
                if let Ok(v) = value.parse::<u32>() {
                    self.interval_ms = v.clamp(INTERVALS_MS[0], 60_000);
                }
            }
            "tray_icon" => flag(&mut self.tray_icon, value),
            "tooltip" => flag(&mut self.tooltip, value),
            _ => {}
        }
    }

    pub fn to_text(&self) -> String {
        let items: Vec<_> = self.visible_items().iter().map(|i| i.key()).collect();
        let side = match self.side {
            Side::Left => "left",
            Side::Right => "right",
        };
        let color = match self.text_color {
            None => "auto".to_string(),
            Some(c) => format!("#{:06x}", c & 0xff_ffff),
        };
        let unit = match self.speed_unit {
            SpeedUnit::Auto => "auto",
            SpeedUnit::Kilobytes => "kb",
            SpeedUnit::Megabytes => "mb",
        };
        let connection = match &self.connection {
            Connection::Auto => "auto".to_string(),
            Connection::All => "all".to_string(),
            Connection::Named(n) => format!("name:{}", n.replace(['\r', '\n'], " ")),
        };
        format!(
            "# traffic-monitor-rs settings\n\
             items = {}\nside = {side}\noffset = {}\nsingle_row = {}\nright_align = {}\n\
             font_name = {}\nfont_size = {}\nbold = {}\ntext_color = {color}\n\
             speed_unit = {unit}\nshort_units = {}\nshow_percent = {}\nspace_before_unit = {}\n\
             connection = {connection}\ninterval_ms = {}\ntray_icon = {}\ntooltip = {}\n",
            items.join(","),
            self.offset,
            self.single_row,
            self.right_align,
            self.font_name,
            self.font_size,
            self.bold,
            self.short_units,
            self.show_percent,
            self.space_before_unit,
            self.interval_ms,
            self.tray_icon,
            self.tooltip,
        )
    }

    /// Loads settings, falling back to the defaults if there is no file yet.
    pub fn load(path: &Path) -> Settings {
        match fs::read(path) {
            Ok(bytes) => Settings::parse(&String::from_utf8_lossy(&bytes)),
            Err(_) => Settings::default(),
        }
    }

    /// Writes to a temporary file first, so an interrupted save cannot leave a
    /// half-written settings file behind.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, self.to_text())?;
        fs::rename(&tmp, path)
    }
}

/// `%APPDATA%\traffic-monitor-rs\config.ini`
pub fn default_path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("traffic-monitor-rs")
        .join("config.ini")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unusual() -> Settings {
        let mut s = Settings {
            side: Side::Right,
            offset: -25,
            single_row: true,
            right_align: true,
            font_name: "Bahnschrift Light".into(),
            font_size: 11,
            bold: true,
            text_color: Some(0x00ff7f),
            speed_unit: SpeedUnit::Megabytes,
            short_units: true,
            show_percent: false,
            space_before_unit: false,
            connection: Connection::Named("Intel(R) Wi-Fi 6 = AX201 #2".into()),
            interval_ms: 2000,
            tray_icon: false,
            tooltip: false,
            ..Settings::default()
        };
        s.set_shown(Item::TotalSpeed, true);
        s.set_shown(Item::Cpu, false);
        s
    }

    #[test]
    fn defaults_match_the_original_setup() {
        let s = Settings::default();
        assert_eq!(
            s.visible_items(),
            [Item::Upload, Item::Download, Item::Cpu, Item::Memory]
        );
        assert_eq!((s.side, s.single_row, s.font_size), (Side::Left, false, 9));
    }

    #[test]
    fn text_round_trips() {
        for s in [Settings::default(), unusual()] {
            assert_eq!(Settings::parse(&s.to_text()), s);
        }
    }

    #[test]
    fn adapter_called_all_is_not_confused_with_all_adapters() {
        let s = Settings {
            connection: Connection::Named("all".into()),
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&s.to_text()).connection, s.connection);
    }

    #[test]
    fn damaged_text_falls_back_to_defaults() {
        let text = "\u{feff}garbage\n=\nitems = nothing\nside = up\nfont_size = big\n\
                    text_color = #12\ninterval_ms = -4\nbold = maybe\nfuture_key = 1";
        assert_eq!(Settings::parse(text), Settings::default());
    }

    #[test]
    fn numbers_are_clamped() {
        let s = Settings::parse("font_size = 900\ninterval_ms = 1\noffset = -99999");
        assert_eq!((s.font_size, s.interval_ms, s.offset), (24, 500, -4000));
    }

    #[test]
    fn last_item_cannot_be_hidden() {
        let mut s = Settings::parse("items = cpu");
        s.set_shown(Item::Cpu, false);
        assert_eq!(s.visible_items(), [Item::Cpu]);
    }

    #[test]
    fn saves_and_loads_a_file() {
        let dir = std::env::temp_dir().join(format!("tmrs-test-{}", std::process::id()));
        let path = dir.join("nested").join("config.ini");
        assert_eq!(Settings::load(&path), Settings::default());
        unusual().save(&path).unwrap();
        Settings::default().save(&path).unwrap();
        unusual().save(&path).unwrap();
        assert_eq!(Settings::load(&path), unusual());
        fs::remove_dir_all(dir).unwrap();
    }
}
