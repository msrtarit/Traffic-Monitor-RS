//! Finding the taskbar and learning its shape.

use crate::{
    layout::{Bar, Span},
    win::{class_name, registry_dword, wide, window_rect},
};
use std::ptr::null;
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            FindWindowW, GetWindow, GetWindowThreadProcessId, IsWindowVisible, GW_CHILD,
            GW_HWNDNEXT, GW_HWNDPREV,
        },
    },
};

const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
/// The window in which Windows 11 draws the whole taskbar.
const CONTENT_CLASS: &str = "Windows.UI.Composition.DesktopWindowContentBridge";

/// The main taskbar, or `None` while Explorer is not running.
pub fn find() -> Option<HWND> {
    let window = unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), null()) };
    (!window.is_null()).then_some(window)
}

fn process(window: HWND) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window, &mut id) };
    id
}

fn children(parent: HWND) -> impl Iterator<Item = HWND> {
    let first = unsafe { GetWindow(parent, GW_CHILD) };
    // The limit guards against windows being reordered while we walk them.
    std::iter::successors(Some(first), |w| Some(unsafe { GetWindow(*w, GW_HWNDNEXT) }))
        .take_while(|w| !w.is_null())
        .take(200)
}

/// Measures the taskbar. `own` is our own window, which is not an obstacle.
pub fn measure(taskbar: HWND, own: HWND) -> Option<Bar> {
    let rect = window_rect(taskbar)?;
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    let mut bar = Bar {
        width,
        height,
        dpi: match unsafe { GetDpiForWindow(taskbar) } {
            0 => 96,
            dpi => dpi as i32,
        },
        tray_left: None,
        strip_height: height,
        centered: registry_dword(ADVANCED, "TaskbarAl") != Some(0),
        widgets: registry_dword(ADVANCED, "TaskbarDa") != Some(0),
        others: Vec::new(),
    };
    let explorer = process(taskbar);
    for child in children(taskbar) {
        let Some(r) = window_rect(child) else {
            continue;
        };
        let (left, right) = (r.left - rect.left, r.right - rect.left);
        if process(child) != explorer {
            // Skip hidden windows and ones that cover (nearly) everything.
            let visible = unsafe { IsWindowVisible(child) } != 0;
            if child != own && visible && right > left && right - left < width / 2 {
                bar.others.push(Span { left, right });
            }
            continue;
        }
        match class_name(child).as_str() {
            "TrayNotifyWnd" if left > 0 && right > left => bar.tray_left = Some(left),
            "Start" if (1..height).contains(&(r.bottom - r.top)) => {
                bar.strip_height = r.bottom - r.top;
            }
            _ => {}
        }
    }
    Some(bar)
}

/// Whether the taskbar's own content is drawn on top of `window`.
pub fn is_covered(window: HWND) -> bool {
    let mut above = window;
    for _ in 0..200 {
        above = unsafe { GetWindow(above, GW_HWNDPREV) };
        if above.is_null() {
            return false;
        }
        if class_name(above) == CONTENT_CLASS {
            return true;
        }
    }
    false
}

/// Whether the taskbar is light, so that text on it has to be dark.
pub fn is_light() -> bool {
    registry_dword(PERSONALIZE, "SystemUsesLightTheme") == Some(1)
}
