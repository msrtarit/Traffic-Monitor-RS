//! The right-click menu, drawn in the style of Material Design 3.
//!
//! This is still an ordinary Windows menu, so keyboard control, submenus,
//! screen readers and closing by clicking elsewhere work as usual. Only the
//! drawing of the rows is done here. In a high-contrast theme Windows draws the
//! menu itself, because the user has chosen those colours for readability.

use crate::{
    render::Canvas,
    win::{class_name, wide},
};
use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{
        Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        },
        Gdi::*,
    },
    System::Threading::GetCurrentThreadId,
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU},
        HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::*,
    },
};

/// One row, a group of rows opening to the side, or a dividing line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// Returned when the row is chosen; 0 for rows that only open a submenu.
    pub id: usize,
    pub text: String,
    /// A character of Windows' icon font.
    pub icon: Option<char>,
    pub checked: bool,
    pub children: Vec<Entry>,
}

impl Entry {
    pub fn action(id: usize, text: &str, icon: char) -> Entry {
        Entry {
            id,
            text: text.into(),
            icon: Some(icon),
            ..Entry::default()
        }
    }

    pub fn choice(id: usize, text: &str, checked: bool) -> Entry {
        Entry {
            id,
            text: text.into(),
            checked,
            ..Entry::default()
        }
    }

    pub fn submenu(text: &str, icon: char, children: Vec<Entry>) -> Entry {
        Entry {
            text: text.into(),
            icon: Some(icon),
            children,
            ..Entry::default()
        }
    }

    pub fn divider() -> Entry {
        Entry::default()
    }

    fn is_divider(&self) -> bool {
        self.text.is_empty()
    }
}

/// Colours as `0xRRGGBB`, named after their Material roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Palette {
    surface_container: u32,
    on_surface: u32,
    on_surface_variant: u32,
    primary: u32,
    outline_variant: u32,
}

/// The baseline Material 3 colour schemes.
const LIGHT: Palette = Palette {
    surface_container: 0xf3_edf7,
    on_surface: 0x1d_1b20,
    on_surface_variant: 0x49_454f,
    primary: 0x67_50a4,
    outline_variant: 0xca_c4d0,
};
const DARK: Palette = Palette {
    surface_container: 0x21_1f26,
    on_surface: 0xe6_e0e9,
    on_surface_variant: 0xca_c4d0,
    primary: 0xd0_bcff,
    outline_variant: 0x49_454f,
};

// Sizes in 96-dpi pixels.
const ROW_HEIGHT: i32 = 40;
const DIVIDER_HEIGHT: i32 = 9;
const EDGE: i32 = 12;
const ICON: i32 = 20;
const MIN_WIDTH: i32 = 180;
const HIGHLIGHT_INSET: i32 = 4;
const HIGHLIGHT_RADIUS: i32 = 8;
const TEXT_SIZE: i32 = 14;

const CHECK: char = '\u{e73e}';
const CHEVRON: char = '\u{e76c}';

struct Font(HFONT);

impl Font {
    fn new(name: &str, pixels: i32) -> Font {
        Font(unsafe {
            CreateFontW(
                -pixels,
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_NATURAL_QUALITY,
                DEFAULT_PITCH as u32,
                wide(name).as_ptr(),
            )
        })
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0) };
    }
}

struct Style {
    palette: Palette,
    dpi: i32,
    text: Font,
    icons: Font,
}

impl Style {
    fn new(palette: Palette, dpi: i32) -> Style {
        let scale = |v: i32| v * dpi / 96;
        Style {
            palette,
            dpi,
            text: Font::new("Segoe UI", scale(TEXT_SIZE)),
            icons: Font::new("Segoe Fluent Icons", scale(16)),
        }
    }

    fn scale(&self, v: i32) -> i32 {
        v * self.dpi / 96
    }

    /// Width and height of a row.
    fn measure(&self, entry: &Entry) -> (i32, i32) {
        if entry.is_divider() {
            return (self.scale(MIN_WIDTH), self.scale(DIVIDER_HEIGHT));
        }
        let canvas = Canvas::new(1, 1);
        let text = wide(&entry.text);
        let mut size = SIZE { cx: 0, cy: 0 };
        unsafe {
            SelectObject(canvas.dc, self.text.0);
            GetTextExtentPoint32W(canvas.dc, text.as_ptr(), text.len() as i32 - 1, &mut size);
        }
        let trailing = if entry.children.is_empty() {
            EDGE + HIGHLIGHT_INSET
        } else {
            EDGE + ICON + EDGE
        };
        let width = self.scale(EDGE + ICON + EDGE) + size.cx + self.scale(trailing);
        (width.max(self.scale(MIN_WIDTH)), self.scale(ROW_HEIGHT))
    }

    fn draw(&self, entry: &Entry, width: i32, height: i32, highlighted: bool) -> Canvas {
        let p = &self.palette;
        let mut canvas = Canvas::new(width, height);
        canvas.pixels().fill(p.surface_container);
        if entry.is_divider() {
            let thickness = self.scale(1).max(1);
            let top = (height - thickness) / 2;
            let row = width as usize;
            let line = top as usize * row..(top + thickness) as usize * row;
            if let Some(line) = canvas.pixels().get_mut(line) {
                line.fill(p.outline_variant);
            }
            return canvas;
        }
        if highlighted {
            // Material's hover layer: the text colour at 8 % (10 % for
            // keyboard focus; Windows does not tell the two apart).
            let inset = self.scale(HIGHLIGHT_INSET);
            let radius = self.scale(HIGHLIGHT_RADIUS) as f32;
            let (w, h) = ((width - 2 * inset) as f32, height as f32);
            for (i, pixel) in canvas.pixels().iter_mut().enumerate() {
                let (x, y) = (i as i32 % width - inset, i as i32 / width);
                let cover = rounded_cover(x as f32 + 0.5, y as f32 + 0.5, w, h, radius);
                *pixel = mix(p.surface_container, p.on_surface, cover * 0.10);
            }
        }

        unsafe { SetBkMode(canvas.dc, TRANSPARENT as i32) };
        let put = |font: &Font, text: &str, color: u32, left: i32, right: i32, align: u32| {
            let mut rect = RECT {
                left,
                top: 0,
                right,
                bottom: height,
            };
            unsafe {
                SelectObject(canvas.dc, font.0);
                SetTextColor(canvas.dc, color_ref(color));
                DrawTextW(
                    canvas.dc,
                    wide(text).as_ptr(),
                    -1,
                    &mut rect,
                    DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | align,
                );
            }
        };
        let icon = |c: char, color: u32, left: i32| {
            let right = left + self.scale(ICON);
            put(&self.icons, &c.to_string(), color, left, right, DT_CENTER);
        };
        let edge = self.scale(EDGE);
        if entry.checked {
            icon(CHECK, p.primary, edge);
        } else if let Some(c) = entry.icon {
            icon(c, p.on_surface_variant, edge);
        }
        let left = self.scale(EDGE + ICON + EDGE);
        put(&self.text, &entry.text, p.on_surface, left, width, DT_LEFT);
        if !entry.children.is_empty() {
            let left = width - self.scale(EDGE + ICON);
            icon(CHEVRON, p.on_surface_variant, left);
        }
        canvas
    }
}

/// How much of a pixel (given by its centre) lies inside a rounded rectangle.
fn rounded_cover(x: f32, y: f32, width: f32, height: f32, radius: f32) -> f32 {
    let radius = radius.min(width / 2.0).min(height / 2.0);
    // Distance to the rectangle that remains after shrinking by the radius.
    let dx = (x - width / 2.0).abs() - (width / 2.0 - radius);
    let dy = (y - height / 2.0).abs() - (height / 2.0 - radius);
    let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
    (0.5 - outside).clamp(0.0, 1.0)
}

fn mix(under: u32, over: u32, amount: f32) -> u32 {
    let part = |shift: u32| {
        let (a, b) = (
            (under >> shift & 0xff) as f32,
            (over >> shift & 0xff) as f32,
        );
        ((a + (b - a) * amount).round() as u32) << shift
    };
    part(16) | part(8) | part(0)
}

/// Windows stores colours as `0xBBGGRR`.
fn color_ref(color: u32) -> COLORREF {
    (color & 0xff) << 16 | color & 0xff00 | color >> 16 & 0xff
}

/// What Windows keeps with each row. Screen readers expect the start of this
/// block to describe the text of rows that a program draws itself.
#[repr(C)]
struct Row {
    signature: u32,
    length: u32,
    text: *const u16,
    buffer: Vec<u16>,
    entry: Entry,
}

const MSAA_SIGNATURE: u32 = 0xaa0d_f00d;

struct Open {
    style: Style,
    /// Shared pointers, because Windows holds on to their addresses.
    rows: Vec<Rc<Row>>,
}

impl Open {
    fn row(&self, data: usize) -> Option<&Row> {
        self.rows
            .iter()
            .map(|r| &**r)
            .find(|r| std::ptr::from_ref(*r) as usize == data)
    }
}

thread_local! {
    static OPEN: RefCell<Option<Rc<Open>>> = const { RefCell::new(None) };
}

fn high_contrast() -> bool {
    unsafe {
        let mut info: HIGHCONTRASTW = zeroed();
        info.cbSize = size_of::<HIGHCONTRASTW>() as u32;
        let size = info.cbSize;
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, (&raw mut info).cast(), 0) != 0
            && info.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

/// Builds a Windows menu. With `rows`, the rows are drawn by this module.
unsafe fn build(entries: &[Entry], rows: &mut Option<Vec<Rc<Row>>>, back: HBRUSH) -> HMENU {
    let menu = CreatePopupMenu();
    for (position, entry) in entries.iter().enumerate() {
        let mut info: MENUITEMINFOW = zeroed();
        info.cbSize = size_of::<MENUITEMINFOW>() as u32;
        info.fMask = MIIM_FTYPE | MIIM_ID | MIIM_STATE;
        info.wID = entry.id as u32;
        if entry.checked {
            info.fState = MFS_CHECKED;
        }
        if entry.is_divider() {
            info.fType = MFT_SEPARATOR;
        }
        if !entry.children.is_empty() {
            info.fMask |= MIIM_SUBMENU;
            info.hSubMenu = build(&entry.children, rows, back);
        }
        let mut text = wide(&entry.text.replace('&', "&&"));
        if let Some(rows) = rows {
            let buffer = wide(&entry.text);
            let row = Rc::new(Row {
                signature: MSAA_SIGNATURE,
                length: buffer.len() as u32 - 1,
                text: buffer.as_ptr(),
                buffer,
                entry: entry.clone(),
            });
            info.fMask |= MIIM_DATA;
            info.fType |= MFT_OWNERDRAW;
            info.dwItemData = Rc::as_ptr(&row) as usize;
            rows.push(row);
        } else if !entry.is_divider() {
            info.fMask |= MIIM_STRING;
            info.dwTypeData = text.as_mut_ptr();
        }
        InsertMenuItemW(menu, position as u32, 1, &info);
    }
    if !back.is_null() {
        let mut info: MENUINFO = zeroed();
        info.cbSize = size_of::<MENUINFO>() as u32;
        info.fMask = MIM_BACKGROUND;
        info.hbrBack = back;
        SetMenuInfo(menu, &info);
    }
    menu
}

/// Shows the menu at a point on the screen and returns the chosen id, or 0.
pub fn show(owner: HWND, entries: &[Entry], at: POINT, light: bool) -> usize {
    unsafe {
        let mut dpi = (96, 96);
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi.0, &mut dpi.1);
        let palette = if light { LIGHT } else { DARK };
        let mut rows = (!high_contrast()).then(Vec::new);
        let back = if rows.is_some() {
            CreateSolidBrush(color_ref(palette.surface_container))
        } else {
            null_mut()
        };
        let menu = build(entries, &mut rows, back);
        if let Some(rows) = rows {
            let open = Open {
                style: Style::new(palette, dpi.0 as i32),
                rows,
            };
            OPEN.with(|o| *o.borrow_mut() = Some(Rc::new(open)));
        }
        // Without this the menu would stay open when clicking elsewhere.
        SetForegroundWindow(owner);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            at.x,
            at.y,
            0,
            owner,
            null(),
        );
        PostMessageW(owner, WM_NULL, 0, 0);
        DestroyMenu(menu);
        OPEN.with(|o| *o.borrow_mut() = None);
        if !back.is_null() {
            DeleteObject(back);
        }
        command as usize
    }
}

/// Rounds the corners of the open menu windows and colours their edge. Windows
/// does not announce new menu windows, so this is done while drawing them.
unsafe extern "system" fn decorate(window: HWND, edge: LPARAM) -> BOOL {
    if class_name(window) == "#32768" {
        for (name, value) in [
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32),
            (DWMWA_BORDER_COLOR, edge as COLORREF),
        ] {
            DwmSetWindowAttribute(window, name as u32, (&raw const value).cast(), 4);
        }
    }
    1
}

/// Closes the menu if it is open.
pub fn close() {
    unsafe { EndMenu() };
}

/// Which row a typed letter means: the next one starting with it, and whether
/// it is the only one, so that it can be activated right away.
fn find_by_letter(texts: &[&str], current: Option<usize>, letter: char) -> Option<(usize, bool)> {
    let letter = letter.to_lowercase().next()?;
    let starts = |t: &str| t.chars().next().and_then(|c| c.to_lowercase().next()) == Some(letter);
    let found: Vec<usize> = (0..texts.len()).filter(|i| starts(texts[*i])).collect();
    let next = found.iter().find(|i| current.is_none_or(|c| **i > c));
    let choice = *next.or(found.first())?;
    Some((choice, found.len() == 1))
}

unsafe fn typed(open: &Open, menu: HMENU, letter: char) -> LRESULT {
    let count = GetMenuItemCount(menu).max(0);
    let texts: Vec<&str> = (0..count)
        .map(|i| {
            let mut info: MENUITEMINFOW = zeroed();
            info.cbSize = size_of::<MENUITEMINFOW>() as u32;
            info.fMask = MIIM_DATA;
            GetMenuItemInfoW(menu, i as u32, 1, &mut info);
            open.row(info.dwItemData).map_or("", |r| &r.entry.text)
        })
        .collect();
    let current = (0..count)
        .find(|i| GetMenuState(menu, *i as u32, MF_BYPOSITION) & MF_HILITE != 0)
        .map(|i| i as usize);
    match find_by_letter(&texts, current, letter) {
        Some((i, only)) => {
            let action = if only { MNC_EXECUTE } else { MNC_SELECT };
            (action << 16 | i as u32) as LRESULT
        }
        None => 0,
    }
}

/// Handles the messages Windows sends to the menu's owner while it is open.
pub fn handle(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if !matches!(message, WM_MEASUREITEM | WM_DRAWITEM | WM_MENUCHAR) {
        return None;
    }
    let open = OPEN.with(|o| o.borrow().clone())?;
    unsafe {
        match message {
            WM_MEASUREITEM => {
                let info = &mut *(lparam as *mut MEASUREITEMSTRUCT);
                let row = open
                    .row(info.itemData)
                    .filter(|_| info.CtlType == ODT_MENU)?;
                let (width, height) = open.style.measure(&row.entry);
                // Windows adds room for its own check mark, which is not used.
                let extra = GetSystemMetricsForDpi(SM_CXMENUCHECK, open.style.dpi as u32);
                info.itemWidth = (width - extra).max(0) as u32;
                info.itemHeight = height as u32;
                Some(1)
            }
            WM_DRAWITEM => {
                let info = &*(lparam as *const DRAWITEMSTRUCT);
                let row = open
                    .row(info.itemData)
                    .filter(|_| info.CtlType == ODT_MENU)?;
                let edge = color_ref(open.style.palette.outline_variant);
                EnumThreadWindows(GetCurrentThreadId(), Some(decorate), edge as LPARAM);
                let r = info.rcItem;
                let (width, height) = (r.right - r.left, r.bottom - r.top);
                let highlighted = info.itemState & ODS_SELECTED != 0;
                let canvas = open.style.draw(&row.entry, width, height, highlighted);
                BitBlt(
                    info.hDC, r.left, r.top, width, height, canvas.dc, 0, 0, SRCCOPY,
                );
                // Keeps Windows from drawing its own submenu arrow on top.
                ExcludeClipRect(info.hDC, r.left, r.top, r.right, r.bottom);
                Some(1)
            }
            _ => {
                let letter = char::from_u32(wparam as u32 & 0xffff)?;
                Some(typed(&open, lparam as HMENU, letter))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast ratio.
    fn contrast(a: u32, b: u32) -> f64 {
        let light = |c: u32| {
            let part = |s: u32| {
                let v = f64::from(c >> s & 0xff) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn colors_are_readable_in_both_themes() {
        for p in [LIGHT, DARK] {
            let hover = mix(p.surface_container, p.on_surface, 0.10);
            for back in [p.surface_container, hover] {
                assert!(contrast(p.on_surface, back) > 7.0);
                assert!(contrast(p.on_surface_variant, back) > 4.5);
                assert!(contrast(p.primary, back) > 4.5);
            }
        }
    }

    #[test]
    fn highlight_is_rounded() {
        let cover = |x, y| rounded_cover(x, y, 100.0, 40.0, 8.0);
        assert_eq!(cover(50.0, 20.0), 1.0);
        assert_eq!(cover(0.5, 0.5), 0.0);
        assert_eq!(cover(0.5, 20.0), 1.0);
        assert_eq!(cover(-3.0, 20.0), 0.0);
        assert!((0.0..1.0).contains(&cover(2.5, 2.5)));
    }

    #[test]
    fn rows_scale_and_fit_their_text() {
        let long = Entry::choice(1, "Realtek PCIe GbE Family Controller #2", false);
        let group = Entry::submenu("Show", 'x', vec![Entry::divider()]);
        for dpi in [96, 120, 144, 192] {
            let style = Style::new(DARK, dpi);
            assert_eq!(style.measure(&long).1, ROW_HEIGHT * dpi / 96);
            assert!(style.measure(&long).0 > style.measure(&group).0);
            assert!(style.measure(&Entry::divider()).1 < style.measure(&group).1);
        }
    }

    #[test]
    fn hovering_and_checking_change_the_picture() {
        let style = Style::new(LIGHT, 96);
        let pixels = |checked, hover| {
            let entry = Entry::choice(1, "CPU use", checked);
            style.draw(&entry, 200, 40, hover).pixels().to_vec()
        };
        let plain = pixels(false, false);
        assert_ne!(plain, pixels(true, false));
        let hover = pixels(false, true);
        assert_ne!(plain[20 * 200 + 190], hover[20 * 200 + 190]);
        // The corners of the row keep the background colour.
        assert_eq!(plain[0], hover[0]);
    }

    #[test]
    fn typing_a_letter_finds_rows() {
        let texts = ["Show", "Network", "", "Settings...", "Exit"];
        assert_eq!(find_by_letter(&texts, None, 'E'), Some((4, true)));
        assert_eq!(find_by_letter(&texts, None, 's'), Some((0, false)));
        assert_eq!(find_by_letter(&texts, Some(0), 's'), Some((3, false)));
        assert_eq!(find_by_letter(&texts, Some(3), 's'), Some((0, false)));
        assert_eq!(find_by_letter(&texts, None, 'q'), None);
    }
}
