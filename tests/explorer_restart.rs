//! Checks that the readings survive Explorer crashing and starting again.
//!
//! This runs on a separate, invisible Windows desktop with a stand-in taskbar,
//! so the real one is left alone. It is ignored by default because it cannot
//! run while the program itself is running (only one copy is allowed):
//!
//!     cargo test --test explorer_restart -- --ignored

use std::{
    mem::{size_of, zeroed},
    path::Path,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, StationsAndDesktops::*, Threading::*},
    UI::WindowsAndMessaging::*,
};

const ROLE: &str = "TMRS_TEST_TASKBAR";
const DESKTOP: &str = "TrafficMonitorRsTest";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A process on the test desktop; killed when dropped.
struct Process(PROCESS_INFORMATION);

impl Process {
    fn start(command: &str) -> Process {
        unsafe {
            let mut desktop = wide(DESKTOP);
            let mut startup: STARTUPINFOW = zeroed();
            startup.cb = size_of::<STARTUPINFOW>() as u32;
            startup.lpDesktop = desktop.as_mut_ptr();
            let mut info = zeroed();
            let started = CreateProcessW(
                null(),
                wide(command).as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_NO_WINDOW,
                null(),
                null(),
                &startup,
                &mut info,
            );
            assert_ne!(started, 0, "{}", std::io::Error::last_os_error());
            Process(info)
        }
    }

    fn exited_within(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0.hProcess, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            TerminateProcess(self.0.hProcess, 1);
            WaitForSingleObject(self.0.hProcess, 5000);
            CloseHandle(self.0.hProcess);
            CloseHandle(self.0.hThread);
        }
    }
}

fn top_level(class: &str) -> Option<HWND> {
    let w = unsafe { FindWindowW(wide(class).as_ptr(), null()) };
    (!w.is_null()).then_some(w)
}

fn meter() -> Option<HWND> {
    let class = wide("TrafficMonitorRs.Meter");
    let w = unsafe {
        FindWindowExW(
            top_level("Shell_TrayWnd")?,
            null_mut(),
            class.as_ptr(),
            null(),
        )
    };
    (!w.is_null() && unsafe { IsWindowVisible(w) } != 0).then_some(w)
}

fn wait_for<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "timed out: {what}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Not a test of its own: the second process that pretends to be Explorer.
#[test]
#[ignore = "helper process of readings_return_after_explorer_crashes"]
fn play_taskbar() {
    if std::env::var_os(ROLE).is_none() {
        return;
    }
    unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
        DefWindowProcW(w, m, a, b)
    }
    unsafe {
        let name = wide("Shell_TrayWnd");
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            null(),
            WS_POPUP | WS_VISIBLE,
            0,
            700,
            1200,
            48,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        assert!(!window.is_null());
        let created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        PostMessageW(HWND_BROADCAST, created, 0, 0);
        let mut message: MSG = zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

#[test]
#[ignore = "cannot run while the program is running"]
fn readings_return_after_explorer_crashes() {
    if std::env::var_os(ROLE).is_some() {
        return;
    }
    assert!(
        top_level("TrafficMonitorRs.Controller").is_none(),
        "exit traffic-monitor-rs before running this test"
    );
    let desktop = unsafe {
        CreateDesktopW(
            wide(DESKTOP).as_ptr(),
            null(),
            null(),
            0,
            GENERIC_ALL,
            null(),
        )
    };
    assert!(!desktop.is_null());
    assert_ne!(unsafe { SetThreadDesktop(desktop) }, 0);

    let config = std::env::temp_dir().join(format!("tmrs-restart-{}", std::process::id()));
    let app = Path::new(env!("CARGO_BIN_EXE_traffic-monitor-rs"));
    let app = format!(
        "\"{}\" --config-dir \"{}\"",
        app.display(),
        config.display()
    );
    let own = std::env::current_exe().unwrap();
    let taskbar = format!("\"{}\" --ignored --exact play_taskbar", own.display());
    std::env::set_var(ROLE, "1");

    // Started before there is a taskbar, as can happen right after signing in.
    let app = Process::start(&app);
    let controller = wait_for("the program", || top_level("TrafficMonitorRs.Controller"));
    let explorer = Process::start(&taskbar);
    let mut before = wait_for("the first meter", meter);

    let mut explorer = Some(explorer);
    for round in 1..=3 {
        drop(explorer.take());
        assert!(top_level("Shell_TrayWnd").is_none());
        assert!(!app.exited_within(1200), "the program died with Explorer");
        explorer = Some(Process::start(&taskbar));
        let after = wait_for("the meter after a restart", meter);
        assert_ne!(after, before, "round {round}");
        before = after;
    }

    unsafe { PostMessageW(controller, WM_CLOSE, 0, 0) };
    assert!(app.exited_within(5000), "the program did not close");
    drop(explorer);
    let _ = std::fs::remove_dir_all(config);
}
