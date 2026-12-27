//! The icon in the notification area.

use crate::{render::Canvas, win::copy_wide};
use std::{
    mem::{size_of, zeroed},
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{CreateBitmap, DeleteObject},
    UI::{
        Shell::{
            Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
            NOTIFYICONDATAW,
        },
        WindowsAndMessaging::{
            CreateIconIndirect, DestroyIcon, GetSystemMetrics, HICON, ICONINFO, SM_CXSMICON,
        },
    },
};

const UP: u32 = 0xff3f_a9f5;
const DOWN: u32 = 0xff4c_c38a;

/// Colour of one icon pixel; `x` and `y` run from 0 to 1. The picture is a
/// blue arrow pointing up next to a green arrow pointing down.
fn icon_pixel(x: f32, y: f32) -> u32 {
    let (x, y, color) = if x < 0.5 {
        (x, y, UP)
    } else {
        (x - 0.5, 1.0 - y, DOWN)
    };
    let from_middle = (x - 0.25).abs();
    let head = (0.08..0.5).contains(&y) && from_middle < (y - 0.08) * 0.55;
    let stem = (0.5..0.92).contains(&y) && from_middle < 0.09;
    if head || stem {
        color
    } else {
        0
    }
}

pub fn create_icon(size: i32) -> HICON {
    let mut canvas = Canvas::new(size, size);
    for (i, pixel) in canvas.pixels().iter_mut().enumerate() {
        let i = i as i32;
        let at = |v: i32| (v as f32 + 0.5) / size as f32;
        *pixel = icon_pixel(at(i % size), at(i / size));
    }
    unsafe {
        let mask = CreateBitmap(size, size, 1, 1, null());
        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: canvas.bitmap,
        };
        let icon = CreateIconIndirect(&info);
        DeleteObject(mask);
        icon
    }
}

pub struct Tray {
    window: HWND,
    message: u32,
    icon: HICON,
    shown: bool,
    tip: String,
}

impl Tray {
    pub fn new(window: HWND, message: u32) -> Tray {
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        Tray {
            window,
            message,
            icon: create_icon(size),
            shown: false,
            tip: String::new(),
        }
    }

    fn send(&self, action: u32) -> bool {
        unsafe {
            let mut data: NOTIFYICONDATAW = zeroed();
            data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = self.window;
            data.uID = 1;
            data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            data.uCallbackMessage = self.message;
            data.hIcon = self.icon;
            copy_wide(&mut data.szTip, &self.tip);
            Shell_NotifyIconW(action, &data) != 0
        }
    }

    /// Explorer forgets all icons when it restarts.
    pub fn forget(&mut self) {
        self.shown = false;
    }

    /// Shows, hides or updates the icon. Called for every reading, so a failed
    /// attempt (Explorer still starting) is simply repeated.
    pub fn update(&mut self, wanted: bool, tip: &str) {
        if !wanted {
            if self.shown {
                self.send(NIM_DELETE);
                self.shown = false;
            }
        } else if !self.shown {
            self.tip = tip.into();
            self.shown = self.send(NIM_ADD);
        } else if self.tip != tip {
            self.tip = tip.into();
            self.shown = self.send(NIM_MODIFY);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.update(false, "");
        unsafe { DestroyIcon(self.icon) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_both_arrows_and_clear_corners() {
        assert_eq!(icon_pixel(0.25, 0.4), UP);
        assert_eq!(icon_pixel(0.75, 0.6), DOWN);
        assert_eq!(icon_pixel(0.0, 0.0), 0);
        assert_eq!(icon_pixel(0.99, 0.99), 0);
    }
}
