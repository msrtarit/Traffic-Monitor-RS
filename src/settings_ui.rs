//! The settings window, built from standard Windows controls.

use crate::{
    autostart,
    config::{Connection, Item, Settings, Side, SpeedUnit, FONT_SIZES, INTERVALS_MS, OFFSETS},
    win::{copy_wide, from_wide, instance, wide},
};
use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Controls::Dialogs::*,
        HiDpi::{
            AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, SystemParametersInfoForDpi,
        },
        Input::KeyboardAndMouse::SetFocus,
        WindowsAndMessaging::*,
    },
};

const CLASS: &str = "TrafficMonitorRs.Settings";
const STYLE: u32 = WS_CAPTION | WS_SYSMENU;
/// Size of the window's inside, in 96-dpi pixels.
const SIZE: (i32, i32) = (452, 436);

const ID_OK: i32 = IDOK;
const ID_CANCEL: i32 = IDCANCEL;
const ID_APPLY: i32 = 3;
const ID_ITEM: i32 = 100;
const ID_SIDE: i32 = 200;
const ID_OFFSET: i32 = 201;
const ID_SINGLE_ROW: i32 = 202;
const ID_RIGHT_ALIGN: i32 = 203;
const ID_FONT: i32 = 204;
const ID_FONT_NAME: i32 = 205;
const ID_COLOR_MODE: i32 = 206;
const ID_COLOR: i32 = 207;
const ID_UNIT: i32 = 300;
const ID_SHORT: i32 = 301;
const ID_PERCENT: i32 = 302;
const ID_SPACE: i32 = 303;
const ID_NETWORK: i32 = 400;
const ID_INTERVAL: i32 = 401;
const ID_TRAY: i32 = 402;
const ID_TOOLTIP: i32 = 403;
const ID_AUTOSTART: i32 = 404;

/// Shorten long text with "..." (missing from the bindings).
const SS_ENDELLIPSIS: u32 = 0x4000;

type Apply = fn(Settings, bool);

struct Dialog {
    window: HWND,
    font: HFONT,
    /// Controls with their 96-dpi rectangles, for moving between screens.
    controls: Vec<(HWND, [i32; 4])>,
    /// Holds what the controls cannot: the font and the custom colour.
    settings: Settings,
    custom_color: u32,
    connections: Vec<Connection>,
    intervals: Vec<u32>,
    apply: Apply,
}

thread_local! {
    static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Dialog) -> R) -> Option<R> {
    DIALOG.with(|d| d.try_borrow_mut().ok()?.as_mut().map(f))
}

fn window() -> Option<HWND> {
    with(|d| d.window)
}

/// Lets the settings window handle Tab, Enter and Escape.
pub fn handles(message: &MSG) -> bool {
    window().is_some_and(|w| unsafe { IsDialogMessageW(w, message) } != 0)
}

pub fn close() {
    if let Some(w) = window() {
        unsafe { DestroyWindow(w) };
    }
}

fn message_font(dpi: u32) -> HFONT {
    unsafe {
        let mut metrics: NONCLIENTMETRICSW = zeroed();
        metrics.cbSize = size_of::<NONCLIENTMETRICSW>() as u32;
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            (&raw mut metrics).cast(),
            0,
            dpi,
        );
        CreateFontIndirectW(&metrics.lfMessageFont)
    }
}

/// Opens the window, or brings it to the front if it is open already.
pub fn open(settings: Settings, adapters: Vec<String>, apply: Apply) {
    unsafe {
        if let Some(w) = window() {
            SetForegroundWindow(w);
            return;
        }
        let class = wide(CLASS);
        let info = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as usize as HBRUSH,
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&info);

        let dpi = GetDpiForSystem();
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: SIZE.0 * dpi as i32 / 96,
            bottom: SIZE.1 * dpi as i32 / 96,
        };
        AdjustWindowRectExForDpi(&mut rect, STYLE, 0, 0, dpi);
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("Traffic Monitor RS settings").as_ptr(),
            STYLE,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
            width,
            height,
            null_mut(),
            null_mut(),
            instance(),
            null(),
        );
        if window.is_null() {
            return;
        }
        let dialog = build(window, settings, adapters, apply);
        let first = dialog.controls.first().map(|c| c.0);
        DIALOG.with(|d| *d.borrow_mut() = Some(dialog));
        arrange();
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        if let Some(first) = first {
            SetFocus(first);
        }
    }
}

struct Builder {
    window: HWND,
    controls: Vec<(HWND, [i32; 4])>,
}

impl Builder {
    fn add(&mut self, class: &str, text: &str, style: u32, id: i32, rect: [i32; 4]) -> HWND {
        let control = unsafe {
            CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                0,
                0,
                self.window,
                id as usize as HMENU,
                instance(),
                null(),
            )
        };
        self.controls.push((control, rect));
        control
    }

    fn group(&mut self, text: &str, rect: [i32; 4]) {
        self.add("BUTTON", text, BS_GROUPBOX as u32, -1, rect);
    }

    fn label(&mut self, text: &str, x: i32, y: i32, width: i32) {
        self.add("STATIC", text, 0, -1, [x, y + 3, width, 18]);
    }

    fn check(&mut self, id: i32, text: &str, on: bool, x: i32, y: i32, width: i32) {
        let style = BS_AUTOCHECKBOX as u32 | WS_TABSTOP;
        let c = self.add("BUTTON", text, style, id, [x, y, width, 20]);
        unsafe { SendMessageW(c, BM_SETCHECK, usize::from(on), 0) };
    }

    fn combo(&mut self, id: i32, options: &[String], selected: usize, rect: [i32; 3]) {
        let style = CBS_DROPDOWNLIST as u32 | WS_VSCROLL | WS_TABSTOP;
        // The height given to a combo box includes its opened list.
        let c = self.add("COMBOBOX", "", style, id, [rect[0], rect[1], rect[2], 200]);
        for option in options {
            unsafe { SendMessageW(c, CB_ADDSTRING, 0, wide(option).as_ptr() as LPARAM) };
        }
        unsafe { SendMessageW(c, CB_SETCURSEL, selected, 0) };
    }

    fn button(&mut self, id: i32, text: &str, style: i32, rect: [i32; 4]) {
        self.add("BUTTON", text, style as u32 | WS_TABSTOP, id, rect);
    }
}

fn font_text(s: &Settings) -> String {
    let bold = if s.bold { " bold" } else { "" };
    format!("{} {}{bold}", s.font_name, s.font_size)
}

fn build(window: HWND, settings: Settings, adapters: Vec<String>, apply: Apply) -> Dialog {
    let s = &settings;
    let mut b = Builder {
        window,
        controls: Vec::new(),
    };

    // The controls come first so that keyboard focus starts on an item.
    for (i, item) in Item::ALL.into_iter().enumerate() {
        let id = ID_ITEM + i as i32;
        b.check(id, item.title(), s.shows(item), 24, 32 + 22 * i as i32, 160);
    }
    b.group("Show in the taskbar", [12, 10, 190, 138]);

    let units = ["Automatic", "Always KB/s", "Always MB/s"].map(String::from);
    let unit = match s.speed_unit {
        SpeedUnit::Auto => 0,
        SpeedUnit::Kilobytes => 1,
        SpeedUnit::Megabytes => 2,
    };
    b.label("Speed unit:", 226, 32, 80);
    b.combo(ID_UNIT, &units, unit, [306, 32, 122]);
    b.check(
        ID_SHORT,
        "Short units (K/s, M/s)",
        s.short_units,
        226,
        62,
        200,
    );
    b.check(
        ID_SPACE,
        "Space before the unit",
        s.space_before_unit,
        226,
        84,
        200,
    );
    b.check(ID_PERCENT, "Show the % sign", s.show_percent, 226, 106, 200);
    b.group("Number format", [214, 10, 226, 138]);

    let sides = ["Left", "Right (by the clock)"].map(String::from);
    b.label("Side:", 24, 178, 50);
    b.combo(
        ID_SIDE,
        &sides,
        usize::from(s.side == Side::Right),
        [80, 178, 140],
    );
    b.label("Shift right by:", 236, 178, 84);
    let edit = WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32;
    b.add(
        "EDIT",
        &s.offset.to_string(),
        edit,
        ID_OFFSET,
        [322, 178, 60, 23],
    );
    b.label("pixels", 388, 178, 42);
    b.label("Font:", 24, 208, 50);
    b.add(
        "STATIC",
        &font_text(s),
        SS_ENDELLIPSIS,
        ID_FONT_NAME,
        [80, 211, 250, 18],
    );
    b.button(ID_FONT, "Choose...", BS_PUSHBUTTON, [342, 206, 86, 25]);
    let colors = ["Match the taskbar", "Custom"].map(String::from);
    b.label("Text:", 24, 238, 50);
    b.combo(
        ID_COLOR_MODE,
        &colors,
        usize::from(s.text_color.is_some()),
        [80, 238, 140],
    );
    b.button(
        ID_COLOR,
        "Custom colour...",
        BS_PUSHBUTTON,
        [236, 237, 120, 25],
    );
    b.check(
        ID_SINGLE_ROW,
        "Everything in one row",
        s.single_row,
        24,
        268,
        190,
    );
    b.check(
        ID_RIGHT_ALIGN,
        "Align values to the right",
        s.right_align,
        236,
        268,
        190,
    );
    b.group("Appearance", [12, 156, 428, 142]);

    let mut connections = vec![Connection::Auto, Connection::All];
    connections.extend(adapters.into_iter().map(Connection::Named));
    if !connections.contains(&s.connection) {
        connections.push(s.connection.clone());
    }
    let names: Vec<String> = connections
        .iter()
        .map(|c| match c {
            Connection::Auto => "Automatic".into(),
            Connection::All => "All adapters".into(),
            Connection::Named(n) => n.clone(),
        })
        .collect();
    let current = connections.iter().position(|c| *c == s.connection);
    b.label("Network:", 24, 328, 56);
    b.combo(ID_NETWORK, &names, current.unwrap_or(0), [80, 328, 196]);

    let mut intervals = INTERVALS_MS.to_vec();
    if !intervals.contains(&s.interval_ms) {
        intervals.push(s.interval_ms);
        intervals.sort_unstable();
    }
    let names: Vec<String> = intervals
        .iter()
        .map(|ms| format!("{} s", f64::from(*ms) / 1000.0))
        .collect();
    let current = intervals.iter().position(|i| *i == s.interval_ms);
    b.label("Update every:", 290, 328, 80);
    b.combo(ID_INTERVAL, &names, current.unwrap_or(0), [372, 328, 56]);
    b.check(ID_TRAY, "Notification area icon", s.tray_icon, 24, 358, 190);
    b.check(
        ID_TOOLTIP,
        "Details when hovering",
        s.tooltip,
        236,
        358,
        190,
    );
    b.group("General", [12, 306, 428, 82]);

    b.check(
        ID_AUTOSTART,
        "Start with Windows",
        autostart::is_enabled(),
        14,
        402,
        150,
    );
    b.button(ID_OK, "OK", BS_DEFPUSHBUTTON, [184, 399, 80, 26]);
    b.button(ID_CANCEL, "Cancel", BS_PUSHBUTTON, [272, 399, 80, 26]);
    b.button(ID_APPLY, "Apply", BS_PUSHBUTTON, [360, 399, 80, 26]);

    Dialog {
        window,
        font: null_mut(),
        controls: b.controls,
        custom_color: settings.text_color.unwrap_or(0xff_ffff),
        settings,
        connections,
        intervals,
        apply,
    }
}

/// Sizes the controls and their font for the screen the window is on.
fn arrange() {
    let Some((window, controls)) = with(|d| (d.window, d.controls.clone())) else {
        return;
    };
    unsafe {
        let dpi = GetDpiForWindow(window);
        let font = message_font(dpi);
        for (control, rect) in controls {
            let [x, y, w, h] = rect.map(|v| v * dpi as i32 / 96);
            SetWindowPos(
                control,
                null_mut(),
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            SendMessageW(control, WM_SETFONT, font as usize, 1);
        }
        if let Some(old) = with(|d| std::mem::replace(&mut d.font, font)) {
            DeleteObject(old);
        }
    }
}

fn control(window: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(window, id) }
}

fn checked(window: HWND, id: i32) -> bool {
    unsafe { SendMessageW(control(window, id), BM_GETCHECK, 0, 0) == 1 }
}

fn chosen(window: HWND, id: i32) -> usize {
    unsafe { SendMessageW(control(window, id), CB_GETCURSEL, 0, 0) }.max(0) as usize
}

fn set_text(window: HWND, id: i32, text: &str) {
    unsafe { SetWindowTextW(control(window, id), wide(text).as_ptr()) };
}

/// Reads the controls. Returns `None` after pointing out invalid input.
fn collect(window: HWND) -> Option<Settings> {
    let (mut s, custom, connections, intervals) = with(|d| {
        (
            d.settings.clone(),
            d.custom_color,
            d.connections.clone(),
            d.intervals.clone(),
        )
    })?;

    let shown = Item::ALL.map(|i| checked(window, ID_ITEM + i as i32));
    if !shown.contains(&true) {
        complain(window, "Choose at least one item to show.", ID_ITEM);
        return None;
    }
    // First switch on, then off, because the last item cannot be switched off.
    for on in [true, false] {
        for (item, _) in Item::ALL.into_iter().zip(shown).filter(|(_, v)| *v == on) {
            s.set_shown(item, on);
        }
    }

    let mut text = [0u16; 16];
    unsafe {
        GetWindowTextW(
            control(window, ID_OFFSET),
            text.as_mut_ptr(),
            text.len() as i32,
        )
    };
    match from_wide(&text).trim().parse::<i32>() {
        Ok(v) if OFFSETS.contains(&v) => s.offset = v,
        _ => {
            let (low, high) = (OFFSETS.start(), OFFSETS.end());
            complain(
                window,
                &format!("The shift has to be a whole number from {low} to {high}."),
                ID_OFFSET,
            );
            return None;
        }
    }

    s.side = [Side::Left, Side::Right][chosen(window, ID_SIDE).min(1)];
    s.single_row = checked(window, ID_SINGLE_ROW);
    s.right_align = checked(window, ID_RIGHT_ALIGN);
    s.text_color = (chosen(window, ID_COLOR_MODE) == 1).then_some(custom);
    s.speed_unit = [SpeedUnit::Auto, SpeedUnit::Kilobytes, SpeedUnit::Megabytes]
        [chosen(window, ID_UNIT).min(2)];
    s.short_units = checked(window, ID_SHORT);
    s.show_percent = checked(window, ID_PERCENT);
    s.space_before_unit = checked(window, ID_SPACE);
    s.connection = connections.get(chosen(window, ID_NETWORK))?.clone();
    s.interval_ms = *intervals.get(chosen(window, ID_INTERVAL))?;
    s.tray_icon = checked(window, ID_TRAY);
    s.tooltip = checked(window, ID_TOOLTIP);
    Some(s)
}

fn complain(window: HWND, text: &str, id: i32) {
    unsafe {
        MessageBoxW(
            window,
            wide(text).as_ptr(),
            wide("Traffic Monitor RS").as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        );
        SetFocus(control(window, id));
    }
}

/// Applies the settings; returns whether they were valid.
fn apply(window: HWND) -> bool {
    let Some(settings) = collect(window) else {
        return false;
    };
    let Some(apply) = with(|d| {
        d.settings = settings.clone();
        d.apply
    }) else {
        return false;
    };
    apply(settings, checked(window, ID_AUTOSTART));
    true
}

fn choose_font(window: HWND) {
    let Some(current) = with(|d| d.settings.clone()) else {
        return;
    };
    unsafe {
        let mut font: LOGFONTW = zeroed();
        copy_wide(&mut font.lfFaceName, &current.font_name);
        font.lfHeight = -(current.font_size * GetDpiForSystem() as i32 + 36) / 72;
        font.lfWeight = if current.bold { FW_BOLD } else { FW_NORMAL } as i32;
        let mut request: CHOOSEFONTW = zeroed();
        request.lStructSize = size_of::<CHOOSEFONTW>() as u32;
        request.hwndOwner = window;
        request.lpLogFont = &mut font;
        request.Flags = CF_SCREENFONTS
            | CF_INITTOLOGFONTSTRUCT
            | CF_NOVERTFONTS
            | CF_NOSCRIPTSEL
            | CF_FORCEFONTEXIST
            | CF_LIMITSIZE;
        request.nSizeMin = *FONT_SIZES.start();
        request.nSizeMax = *FONT_SIZES.end();
        if ChooseFontW(&mut request) == 0 {
            return;
        }
        let text = with(|d| {
            d.settings.font_name = from_wide(&font.lfFaceName);
            d.settings.font_size =
                ((request.iPointSize + 5) / 10).clamp(*FONT_SIZES.start(), *FONT_SIZES.end());
            d.settings.bold = font.lfWeight >= FW_SEMIBOLD as i32;
            font_text(&d.settings)
        });
        set_text(window, ID_FONT_NAME, &text.unwrap_or_default());
    }
}

/// Windows stores colours as `0xBBGGRR`; the same swap converts both ways.
fn swap_red_blue(color: u32) -> u32 {
    (color & 0xff) << 16 | color & 0xff00 | color >> 16 & 0xff
}

fn choose_color(window: HWND) {
    let Some(current) = with(|d| d.custom_color) else {
        return;
    };
    unsafe {
        let mut palette = [0x00ff_ffffu32; 16];
        let mut request: CHOOSECOLORW = zeroed();
        request.lStructSize = size_of::<CHOOSECOLORW>() as u32;
        request.hwndOwner = window;
        request.rgbResult = swap_red_blue(current);
        request.lpCustColors = palette.as_mut_ptr();
        request.Flags = CC_RGBINIT | CC_FULLOPEN;
        if ChooseColorW(&mut request) != 0 {
            with(|d| d.custom_color = swap_red_blue(request.rgbResult));
            SendMessageW(control(window, ID_COLOR_MODE), CB_SETCURSEL, 1, 0);
        }
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_COMMAND if (wparam >> 16) as u32 == BN_CLICKED => match (wparam & 0xffff) as i32 {
            ID_OK => {
                if apply(window) {
                    DestroyWindow(window);
                }
            }
            ID_APPLY => {
                apply(window);
            }
            ID_CANCEL => {
                DestroyWindow(window);
            }
            ID_FONT => choose_font(window),
            ID_COLOR => choose_color(window),
            _ => {}
        },
        WM_DPICHANGED => {
            let r = &*(lparam as *const RECT);
            SetWindowPos(
                window,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            arrange();
        }
        WM_NCDESTROY => {
            if let Some(dialog) = DIALOG.with(|d| d.borrow_mut().take()) {
                DeleteObject(dialog.font);
            }
        }
        _ => return DefWindowProcW(window, message, wparam, lparam),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_swap_is_its_own_inverse() {
        assert_eq!(swap_red_blue(0x11_2233), 0x33_2211);
        assert_eq!(swap_red_blue(swap_red_blue(0xab_cdef)), 0xab_cdef);
    }
}
