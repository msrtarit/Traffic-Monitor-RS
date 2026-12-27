//! The "About" window.

use crate::win::{instance, wide};
use std::{
    cell::Cell,
    mem::{size_of, transmute, zeroed},
    ptr::{null, null_mut},
};
use windows_sys::{
    core::{HRESULT, PCWSTR},
    Win32::{
        Foundation::{BOOL, HWND, LPARAM, WPARAM},
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
        UI::{
            Controls::{
                TASKDIALOGCONFIG, TDCBF_CLOSE_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION,
                TDF_ENABLE_HYPERLINKS, TDF_SIZE_TO_CONTENT, TDN_CREATED, TDN_DESTROYED,
                TDN_HYPERLINK_CLICKED,
            },
            Shell::ShellExecuteW,
            WindowsAndMessaging::{PostMessageW, SetForegroundWindow, SW_SHOWNORMAL, WM_CLOSE},
        },
    },
};

const GITHUB: &str = "https://github.com/msrtarit";
const PORTFOLIO: &str = "https://shahriar.bro.bd/";
const ORIGINAL: &str = "https://github.com/zhongyang219/TrafficMonitor";
const LINKS: [&str; 3] = [GITHUB, PORTFOLIO, ORIGINAL];

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
}

fn text() -> String {
    let link = |url: &str| {
        let shown = url.trim_start_matches("https://").trim_end_matches('/');
        format!("<a href=\"{url}\">{shown}</a>")
    };
    format!(
        "Live network speed, CPU and memory use in the Windows 11 taskbar.\n\n\
         Made by Shahriar Tarit, cybersecurity researcher and M.Sc. student in \
         Computer Science and Engineering at BUET, Dhaka.\n\n\
         GitHub: {}\nPortfolio: {}\n\n\
         Modelled on TrafficMonitor by zhongyang219:\n{}",
        link(GITHUB),
        link(PORTFOLIO),
        link(ORIGINAL)
    )
}

unsafe extern "system" fn callback(
    window: HWND,
    event: i32,
    _wparam: WPARAM,
    lparam: LPARAM,
    _data: isize,
) -> HRESULT {
    match event {
        TDN_CREATED => {
            WINDOW.set(window);
            SetForegroundWindow(window);
        }
        TDN_DESTROYED => WINDOW.set(null_mut()),
        TDN_HYPERLINK_CLICKED => {
            let clicked = lparam as PCWSTR;
            let length = (0..512).take_while(|i| *clicked.add(*i) != 0).count();
            let clicked = String::from_utf16_lossy(std::slice::from_raw_parts(clicked, length));
            if LINKS.contains(&clicked.as_str()) {
                let url = wide(&clicked);
                ShellExecuteW(window, null(), url.as_ptr(), null(), null(), SW_SHOWNORMAL);
            }
        }
        _ => {}
    }
    0
}

/// Shows the window and waits until it is closed.
pub fn open() {
    let window = WINDOW.get();
    if !window.is_null() {
        unsafe { SetForegroundWindow(window) };
        return;
    }
    type TaskDialogIndirect = unsafe extern "system" fn(
        *const TASKDIALOGCONFIG,
        *mut i32,
        *mut i32,
        *mut BOOL,
    ) -> HRESULT;
    let title = wide("About Traffic Monitor RS");
    let heading = wide(concat!("Traffic Monitor RS ", env!("CARGO_PKG_VERSION")));
    let content = wide(&text());
    unsafe {
        // Looked up here because only programs with our manifest get the
        // library version that has this function; test programs do not.
        let library = LoadLibraryW(wide("comctl32.dll").as_ptr());
        let Some(function) = GetProcAddress(library, c"TaskDialogIndirect".as_ptr().cast()) else {
            return;
        };
        let show: TaskDialogIndirect = transmute(function);
        let mut config: TASKDIALOGCONFIG = zeroed();
        config.cbSize = size_of::<TASKDIALOGCONFIG>() as u32;
        config.hInstance = instance();
        config.dwFlags =
            TDF_ENABLE_HYPERLINKS | TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT;
        config.dwCommonButtons = TDCBF_CLOSE_BUTTON;
        config.pszWindowTitle = title.as_ptr();
        config.pszMainInstruction = heading.as_ptr();
        config.pszContent = content.as_ptr();
        config.pfCallback = Some(callback);
        show(&config, null_mut(), null_mut(), null_mut());
    }
}

pub fn close() {
    let window = WINDOW.get();
    if !window.is_null() {
        unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_link_is_shown_and_can_be_opened() {
        let text = text();
        assert_eq!(text.matches("<a href=").count(), LINKS.len());
        for url in LINKS {
            assert!(url.starts_with("https://"));
            assert!(text.contains(&format!("<a href=\"{url}\">")));
        }
    }
}
