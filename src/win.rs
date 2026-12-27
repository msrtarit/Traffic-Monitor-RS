//! Small helpers shared by the modules that call Windows.

use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
    UI::WindowsAndMessaging::{GetClassNameW, GetWindowRect},
};

/// UTF-16 text with the terminating zero Windows expects.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Copies text into a fixed-size buffer, cutting it if it is too long.
pub fn copy_wide(target: &mut [u16], text: &str) {
    let Some(room) = target.len().checked_sub(1) else {
        return;
    };
    let mut end = 0;
    for (slot, unit) in target[..room].iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
        end += 1;
    }
    target[end] = 0;
}

pub fn from_wide(text: &[u16]) -> String {
    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

pub fn class_name(window: HWND) -> String {
    let mut buffer = [0u16; 128];
    unsafe { GetClassNameW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    from_wide(&buffer)
}

pub fn window_rect(window: HWND) -> Option<RECT> {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    (!window.is_null() && unsafe { GetWindowRect(window, &mut rect) } != 0).then_some(rect)
}

/// Reads a number from the current user's registry.
pub fn registry_dword(key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(value)
}

/// The module handle of this program.
pub fn instance() -> windows_sys::Win32::Foundation::HINSTANCE {
    unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_conversion() {
        let mut buffer = [9u16; 4];
        copy_wide(&mut buffer, "abcdef");
        assert_eq!(from_wide(&buffer), "abc");
        copy_wide(&mut buffer, "x");
        assert_eq!(from_wide(&buffer), "x");
        assert_eq!(from_wide(&wide("↑: ")), "↑: ");
        copy_wide(&mut [], "x");
    }
}
