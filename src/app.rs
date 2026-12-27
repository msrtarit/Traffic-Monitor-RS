//! The running program: windows, menu and message loop.
//!
//! There are two windows on the main thread. The hidden *controller* lives as
//! long as the program does and receives readings, tray clicks and system
//! messages. The *meter* is a child of the taskbar, so it disappears together
//! with Explorer and is created again when the taskbar comes back. A second
//! thread takes the readings, so a slow measurement can never make the
//! taskbar (which shares its input queue with the meter) wait.
//!
//! Windows may call a window procedure while another call into Windows is
//! still in progress. To keep that harmless, messages that Windows *sends* are
//! only turned into posted ones, and no `RefCell` borrow is held while a menu
//! or window runs its own message loop.

use crate::{
    about, autostart,
    config::{Connection, Item, Settings},
    format::{self, Reading},
    layout,
    render::{self, Font, FontSpec, Picture, Text},
    sampler::Sampler,
    settings_ui, taskbar,
    tray::Tray,
    win::{instance, wide},
};
use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
    },
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::*,
    System::Threading::CreateMutexW,
    UI::{Controls::*, Shell::ShellExecuteW, WindowsAndMessaging::*},
};

const CONTROLLER_CLASS: &str = "TrafficMonitorRs.Controller";
const METER_CLASS: &str = "TrafficMonitorRs.Meter";
const TITLE: &str = "Traffic Monitor RS";

/// New readings are available, or something about the desktop changed.
const MSG_REFRESH: u32 = WM_APP + 1;
const MSG_TRAY: u32 = WM_APP + 2;
/// Sent by a second copy of the program before it exits.
const MSG_SHOW_SETTINGS: u32 = WM_APP + 3;

const CMD_SETTINGS: usize = 1;
const CMD_TASK_MANAGER: usize = 2;
const CMD_EXIT: usize = 3;
const CMD_AUTO: usize = 4;
const CMD_ALL: usize = 5;
const CMD_ABOUT: usize = 6;
const CMD_ITEM: usize = 100;
const CMD_ADAPTER: usize = 1000;

/// Data exchanged with the measuring thread.
struct Shared {
    /// What to measure, how often, and whether to stop.
    wanted: Mutex<(Connection, Duration, bool)>,
    changed: Condvar,
    latest: Mutex<(Reading, Vec<String>)>,
    /// A refresh message is on its way, so no second one is needed.
    pending: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn measure_until_stopped(shared: &Shared, controller: isize) {
    let mut sampler = Sampler::new();
    let mut wanted = lock(&shared.wanted);
    loop {
        let (connection, interval, stop) = wanted.clone();
        if stop {
            return;
        }
        drop(wanted);
        *lock(&shared.latest) = sampler.read(&connection);
        if !shared.pending.swap(true, Ordering::AcqRel) {
            unsafe { PostMessageW(controller as HWND, MSG_REFRESH, 0, 0) };
        }
        wanted = lock(&shared.wanted);
        // A change made while the reading was taken has to be noticed too.
        if *wanted == (connection, interval, false) {
            wanted = shared
                .changed
                .wait_timeout(wanted, interval)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// The window inside the taskbar.
struct Meter {
    window: HWND,
    tooltip: HWND,
    parent: HWND,
    drawn: Option<(Picture, i32, i32)>,
    tip: String,
}

struct App {
    controller: HWND,
    taskbar_created: u32,
    path: PathBuf,
    settings: RefCell<Settings>,
    shared: Arc<Shared>,
    meter: RefCell<Option<Meter>>,
    font: RefCell<Option<Font>>,
    tray: RefCell<Tray>,
    menu_open: Cell<bool>,
}

thread_local! {
    static APP: RefCell<Option<&'static App>> = const { RefCell::new(None) };
}

fn app() -> Option<&'static App> {
    APP.with(|a| *a.borrow())
}

pub fn show_error(text: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(text).as_ptr(),
            wide(TITLE).as_ptr(),
            MB_OK | MB_ICONWARNING,
        )
    };
}

/// Runs the program until the user exits it.
pub fn run(path: PathBuf) -> Result<(), String> {
    unsafe {
        // Only one copy at a time. The handle is released by Windows on exit.
        let mutex = CreateMutexW(null(), 0, wide("Local\\TrafficMonitorRs").as_ptr());
        if !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            let other = FindWindowW(wide(CONTROLLER_CLASS).as_ptr(), null());
            if !other.is_null() {
                let mut process = 0;
                GetWindowThreadProcessId(other, &mut process);
                AllowSetForegroundWindow(process);
                PostMessageW(other, MSG_SHOW_SETTINGS, 0, 0);
            }
            return Ok(());
        }

        // Loads the library that provides tooltips and modern-looking controls.
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES | ICC_STANDARD_CLASSES,
        });
        register(CONTROLLER_CLASS, controller_proc);
        register(METER_CLASS, meter_proc);
        // An ordinary hidden window: message-only windows do not receive the
        // broadcast that announces a new taskbar.
        let controller = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            wide(CONTROLLER_CLASS).as_ptr(),
            wide(TITLE).as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance(),
            null(),
        );
        if controller.is_null() {
            return Err(format!(
                "Could not start: {}",
                std::io::Error::last_os_error()
            ));
        }

        let settings = Settings::load(&path);
        let shared = Arc::new(Shared {
            wanted: Mutex::new((
                settings.connection.clone(),
                Duration::from_millis(settings.interval_ms.into()),
                false,
            )),
            changed: Condvar::new(),
            latest: Mutex::default(),
            pending: AtomicBool::new(false),
        });
        // Lives until the process ends; there is exactly one.
        let app: &'static App = Box::leak(Box::new(App {
            controller,
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            path,
            settings: RefCell::new(settings),
            shared: shared.clone(),
            meter: RefCell::new(None),
            font: RefCell::new(None),
            tray: RefCell::new(Tray::new(controller, MSG_TRAY)),
            menu_open: Cell::new(false),
        }));
        APP.with(|a| *a.borrow_mut() = Some(app));

        let handle = controller as isize;
        let worker = std::thread::Builder::new()
            .name("measure".into())
            .stack_size(256 * 1024)
            .spawn(move || measure_until_stopped(&shared, handle))
            .map_err(|e| format!("Could not start measuring: {e}"))?;

        let mut message: MSG = zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            if !settings_ui::handles(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }

        lock(&app.shared.wanted).2 = true;
        app.shared.changed.notify_all();
        let _ = worker.join();
        Ok(())
    }
}

type Procedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

unsafe fn register(name: &str, procedure: Procedure) {
    let name = wide(name);
    let class = WNDCLASSW {
        style: CS_DBLCLKS,
        lpfnWndProc: Some(procedure),
        hInstance: instance(),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: name.as_ptr(),
        ..zeroed()
    };
    RegisterClassW(&class);
}

unsafe extern "system" fn controller_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(app) = app() else {
        return DefWindowProcW(window, message, wparam, lparam);
    };
    match message {
        MSG_REFRESH => {
            // `wparam` is set when Explorer has restarted.
            if wparam == 0 {
                app.shared.pending.store(false, Ordering::Release);
            } else {
                app.tray.borrow_mut().forget();
            }
            app.refresh();
        }
        MSG_TRAY => match lparam as u32 {
            WM_RBUTTONUP | WM_CONTEXTMENU => app.show_menu(),
            WM_LBUTTONDBLCLK => app.show_settings(),
            _ => {}
        },
        MSG_SHOW_SETTINGS => app.show_settings(),
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_THEMECHANGED => {
            PostMessageW(window, MSG_REFRESH, 0, 0);
        }
        WM_CLOSE => app.exit(),
        WM_ENDSESSION if wparam != 0 => app.exit(),
        m if m == app.taskbar_created => {
            PostMessageW(window, MSG_REFRESH, 1, 0);
        }
        _ => return DefWindowProcW(window, message, wparam, lparam),
    }
    0
}

unsafe extern "system" fn meter_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // Clicking the readings must not take the focus away from anything.
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_RBUTTONUP => {
            if let Some(app) = app() {
                app.show_menu();
            }
        }
        WM_LBUTTONDBLCLK => open_task_manager(),
        _ => return DefWindowProcW(window, message, wparam, lparam),
    }
    0
}

fn open_task_manager() {
    unsafe {
        ShellExecuteW(
            null_mut(),
            null(),
            wide("taskmgr.exe").as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
}

impl Meter {
    fn create(parent: HWND) -> Option<Meter> {
        unsafe {
            let window = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                wide(METER_CLASS).as_ptr(),
                wide(TITLE).as_ptr(),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                parent,
                null_mut(),
                instance(),
                null(),
            );
            if window.is_null() {
                return None;
            }
            let tooltip = CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                null(),
                WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
                0,
                0,
                0,
                0,
                window,
                null_mut(),
                instance(),
                null(),
            );
            let mut meter = Meter {
                window,
                tooltip,
                parent,
                drawn: None,
                tip: String::new(),
            };
            meter.send_tip(TTM_ADDTOOLW);
            // Setting any width allows several lines.
            SendMessageW(tooltip, TTM_SETMAXTIPWIDTH, 0, 2000);
            Some(meter)
        }
    }

    fn send_tip(&mut self, message: u32) {
        let mut text = wide(&self.tip);
        let info = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_IDISHWND | TTF_SUBCLASS,
            hwnd: self.window,
            uId: self.window as usize,
            lpszText: text.as_mut_ptr(),
            ..unsafe { zeroed() }
        };
        unsafe { SendMessageW(self.tooltip, message, 0, &raw const info as LPARAM) };
    }

    fn set_tip(&mut self, tip: String) {
        if tip != self.tip {
            self.tip = tip;
            self.send_tip(TTM_UPDATETIPTEXTW);
        }
    }

    fn is_alive_in(&self, taskbar: HWND) -> bool {
        self.parent == taskbar && unsafe { IsWindow(self.window) } != 0
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        // Destroys the tooltip as well, because the meter owns it.
        unsafe { DestroyWindow(self.window) };
    }
}

impl App {
    /// Brings the taskbar window and the tray icon up to date.
    fn refresh(&self) {
        let settings = self.settings.borrow().clone();
        let reading = lock(&self.shared.latest).0.clone();
        let tip = format::tooltip(&reading);
        self.tray.borrow_mut().update(settings.tray_icon, &tip);

        let mut slot = self.meter.borrow_mut();
        let Some(parent) = taskbar::find() else {
            // Explorer is restarting.
            *slot = None;
            return;
        };
        if !slot.as_ref().is_some_and(|m| m.is_alive_in(parent)) {
            *slot = None;
            *slot = Meter::create(parent);
        }
        let Some(meter) = slot.as_mut() else {
            return;
        };
        meter.set_tip(if settings.tooltip { tip } else { String::new() });

        let Some(bar) = taskbar::measure(parent, meter.window) else {
            return;
        };
        let spec = FontSpec {
            name: settings.font_name.clone(),
            points: settings.font_size,
            bold: settings.bold,
            dpi: bar.dpi,
        };
        let mut font = self.font.borrow_mut();
        if font.as_ref().is_none_or(|f| f.spec != spec) {
            *font = Some(Font::new(spec));
            meter.drawn = None;
        }
        let Some(font) = font.as_ref() else {
            return;
        };

        let picture = compose(&settings, &reading, &bar, font, taskbar::is_light());
        let x = layout::place(&bar, picture.width, settings.side, settings.offset);
        // On touch devices the taskbar window is taller than its visible part.
        let y = bar.height - bar.strip_height;
        let state = (picture, x, y);
        let covered = taskbar::is_covered(meter.window);
        if meter.drawn.as_ref() == Some(&state) && !covered {
            return;
        }
        if render::paint(meter.window, &state.0, font) {
            let (width, height) = (state.0.width, state.0.height);
            // Raising the window puts it above the taskbar's own content. This
            // is only done when needed, to not compete with similar programs.
            let order = if covered || meter.drawn.is_none() {
                0
            } else {
                SWP_NOZORDER
            };
            unsafe {
                SetWindowPos(
                    meter.window,
                    HWND_TOP,
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW | order,
                )
            };
            meter.drawn = Some(state);
        }
    }

    /// Changes the settings, saves them and shows the result at once.
    fn change(&self, edit: impl FnOnce(&mut Settings)) {
        let settings = {
            let mut current = self.settings.borrow_mut();
            edit(&mut current);
            current.clone()
        };
        {
            let mut wanted = lock(&self.shared.wanted);
            wanted.0 = settings.connection.clone();
            wanted.1 = Duration::from_millis(settings.interval_ms.into());
        }
        self.shared.changed.notify_all();
        self.refresh();
        if let Err(e) = settings.save(&self.path) {
            show_error(&format!(
                "The settings could not be saved to {}.\n\n{e}",
                self.path.display()
            ));
        }
    }

    fn show_settings(&self) {
        let adapters = lock(&self.shared.latest).1.clone();
        let settings = self.settings.borrow().clone();
        settings_ui::open(settings, adapters, |new, start_with_windows| {
            let Some(app) = app() else {
                return;
            };
            app.change(|s| *s = new);
            if start_with_windows != autostart::is_enabled() {
                if let Err(e) = autostart::set(start_with_windows) {
                    show_error(&format!(
                        "Starting with Windows could not be changed.\n\n{e}"
                    ));
                }
            }
        });
    }

    fn show_menu(&self) {
        // A second right-click arrives while the menu is still open.
        if self.menu_open.replace(true) {
            return;
        }
        let settings = self.settings.borrow().clone();
        let mut adapters = lock(&self.shared.latest).1.clone();
        if let Connection::Named(name) = &settings.connection {
            if !adapters.contains(name) {
                adapters.push(name.clone());
            }
        }
        let command = unsafe {
            let add = |menu: HMENU, id: usize, text: &str, checked: bool| {
                let state = if checked { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(menu, MF_STRING | state, id, wide(text).as_ptr());
            };
            let items = CreatePopupMenu();
            for (i, item) in Item::ALL.into_iter().enumerate() {
                add(items, CMD_ITEM + i, item.title(), settings.shows(item));
            }
            let network = CreatePopupMenu();
            let connection = &settings.connection;
            add(
                network,
                CMD_AUTO,
                "Automatic",
                *connection == Connection::Auto,
            );
            add(
                network,
                CMD_ALL,
                "All adapters",
                *connection == Connection::All,
            );
            AppendMenuW(network, MF_SEPARATOR, 0, null());
            for (i, name) in adapters.iter().enumerate() {
                let checked = matches!(connection, Connection::Named(n) if n == name);
                add(network, CMD_ADAPTER + i, &name.replace('&', "&&"), checked);
            }
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_POPUP, items as usize, wide("Show").as_ptr());
            AppendMenuW(menu, MF_POPUP, network as usize, wide("Network").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            add(menu, CMD_TASK_MANAGER, "Task Manager", false);
            add(menu, CMD_SETTINGS, "Settings...", false);
            add(menu, CMD_ABOUT, "About...", false);
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            add(menu, CMD_EXIT, "Exit", false);

            let mut at = POINT { x: 0, y: 0 };
            GetCursorPos(&mut at);
            // Without this the menu would stay open when clicking elsewhere.
            SetForegroundWindow(self.controller);
            let command = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                at.x,
                at.y,
                0,
                self.controller,
                null(),
            );
            PostMessageW(self.controller, WM_NULL, 0, 0);
            DestroyMenu(menu);
            command as usize
        };
        self.menu_open.set(false);

        match command {
            CMD_SETTINGS => self.show_settings(),
            CMD_TASK_MANAGER => open_task_manager(),
            CMD_ABOUT => about::open(),
            CMD_EXIT => self.exit(),
            CMD_AUTO => self.change(|s| s.connection = Connection::Auto),
            CMD_ALL => self.change(|s| s.connection = Connection::All),
            c if c >= CMD_ADAPTER => {
                if let Some(name) = adapters.get(c - CMD_ADAPTER) {
                    self.change(|s| s.connection = Connection::Named(name.clone()));
                }
            }
            c if c >= CMD_ITEM => {
                if let Some(item) = Item::ALL.get(c - CMD_ITEM) {
                    self.change(|s| s.set_shown(*item, !settings.shows(*item)));
                }
            }
            _ => {}
        }
    }

    fn exit(&self) {
        settings_ui::close();
        about::close();
        *self.meter.borrow_mut() = None;
        self.tray.borrow_mut().update(false, "");
        unsafe { PostQuitMessage(0) };
    }
}

/// Works out the texts and their places.
fn compose(
    settings: &Settings,
    reading: &Reading,
    bar: &layout::Bar,
    font: &Font,
    light: bool,
) -> Picture {
    let items = settings.visible_items();
    let values: Vec<String> = items
        .iter()
        .map(|i| format::value(*i, reading, settings))
        .collect();
    let cells: Vec<layout::Cell> = items
        .iter()
        .zip(&values)
        .map(|(item, value)| {
            let samples = format::width_samples(*item, settings);
            let texts = [item.label(), value.as_str()]
                .into_iter()
                .chain(samples.iter().map(String::as_str));
            let widths = font.measure(texts);
            layout::Cell {
                label: widths[0],
                value: widths[1..].iter().copied().max().unwrap_or(0),
            }
        })
        .collect();
    let (slots, width) = layout::arrange(
        &cells,
        bar.strip_height,
        bar.scale(10),
        bar.scale(4),
        settings.single_row,
    );
    let texts = items
        .iter()
        .zip(values)
        .zip(cells.iter().zip(slots))
        .map(|((item, value), (cell, slot))| Text {
            slot,
            label: item.label(),
            label_width: cell.label,
            value,
        })
        .collect();
    Picture {
        width,
        height: bar.strip_height,
        color: settings
            .text_color
            .unwrap_or(if light { 0x00_0000 } else { 0xff_ffff }),
        right_align: settings.right_align,
        texts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(height: i32, dpi: i32) -> layout::Bar {
        layout::Bar {
            width: 1920,
            height,
            dpi,
            tray_left: None,
            strip_height: height,
            centered: true,
            widgets: false,
            others: vec![],
        }
    }

    fn font(dpi: i32) -> Font {
        Font::new(FontSpec {
            name: "Segoe UI".into(),
            points: 9,
            bold: false,
            dpi,
        })
    }

    fn reading() -> Reading {
        Reading {
            upload: 91_000_000,
            download: 850_000,
            cpu: Some(100),
            memory: Some(88),
            ..Reading::default()
        }
    }

    /// Brightness of each pixel (0 to 255) after Windows blends it onto a grey
    /// background.
    fn blend(pixels: &[u32], background: u32) -> Vec<u32> {
        let mix = |p: &u32| (p & 0xff) + background * (255 - (p >> 24)) / 255;
        pixels.iter().map(mix).collect()
    }

    #[test]
    fn two_rows_fit_at_every_display_scaling() {
        // Normal (48) and small (32) taskbars.
        for (base, dpi) in [48, 32]
            .into_iter()
            .flat_map(|b| [96, 120, 144, 168, 192, 240].map(|d| (b, d)))
        {
            let bar = bar(base * dpi / 96, dpi);
            let font = font(dpi);
            let picture = compose(&Settings::default(), &reading(), &bar, &font, false);
            let mut canvas = render::draw(&picture, &font);
            let pixels = canvas.pixels();
            let width = picture.width as usize;
            let ink = |p: &u32| p >> 24 > 60;
            assert!(
                !pixels[..width].iter().any(ink),
                "cut at the top: {base} {dpi}"
            );
            let last = pixels.len() - width;
            assert!(
                !pixels[last..].iter().any(ink),
                "cut at the bottom: {base} {dpi}"
            );
            for t in &picture.texts {
                assert!(t.slot.x + t.slot.width <= picture.width);
                let row = (t.slot.y + t.slot.height / 2) as usize * width;
                let slot = row + t.slot.x as usize..row + (t.slot.x + t.slot.width) as usize;
                assert!(pixels[slot].iter().any(ink), "no text: {base} {dpi}");
            }
        }
    }

    #[test]
    fn text_stands_out_on_light_and_dark_taskbars() {
        let (bar, font) = (bar(48, 96), font(96));
        for (light, background) in [(true, 0xee), (false, 0x1c)] {
            let picture = compose(&Settings::default(), &reading(), &bar, &font, light);
            let mut canvas = render::draw(&picture, &font);
            let shades = blend(canvas.pixels(), background);
            let strongest = shades.iter().map(|s| s.abs_diff(background)).max();
            assert!(strongest.unwrap() > 150, "light: {light}");
            // Empty areas must look exactly like the taskbar, give or take the
            // trace that keeps them clickable.
            assert!(shades[0].abs_diff(background) <= 1, "light: {light}");
        }
    }

    #[test]
    fn width_stays_put_while_everyday_values_change() {
        let (bar, font) = (bar(48, 96), font(96));
        let quiet = compose(
            &Settings::default(),
            &Reading::default(),
            &bar,
            &font,
            false,
        );
        let mut busy = reading();
        busy.upload = 60_000_000;
        let busy = compose(&Settings::default(), &busy, &bar, &font, false);
        assert_eq!(quiet.width, busy.width);
    }
}
