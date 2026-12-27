//! Drawing text onto a transparent window.

use crate::{layout::Slot, win::wide};
use std::{
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT, SIZE},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA},
};

/// What identifies a font; a new one is created when any of this changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontSpec {
    pub name: String,
    pub points: i32,
    pub bold: bool,
    pub dpi: i32,
}

pub struct Font {
    handle: HFONT,
    pub spec: FontSpec,
}

impl Font {
    pub fn new(spec: FontSpec) -> Font {
        // ClearType gives lighter, better shaped letters than plain grey-scale
        // smoothing. `tint` averages its colours, because coloured fringes
        // cannot be blended onto an unknown background.
        let handle = unsafe {
            CreateFontW(
                -(spec.points * spec.dpi + 36) / 72,
                0,
                0,
                0,
                if spec.bold { FW_BOLD } else { FW_NORMAL } as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_NATURAL_QUALITY,
                DEFAULT_PITCH as u32,
                wide(&spec.name).as_ptr(),
            )
        };
        Font { handle, spec }
    }

    /// Text widths in pixels.
    pub fn measure<'a>(&self, texts: impl Iterator<Item = &'a str>) -> Vec<i32> {
        let canvas = Canvas::new(1, 1);
        unsafe { SelectObject(canvas.dc, self.handle) };
        texts
            .map(|text| {
                let text = wide(text);
                let mut size = SIZE { cx: 0, cy: 0 };
                unsafe {
                    GetTextExtentPoint32W(
                        canvas.dc,
                        text.as_ptr(),
                        text.len() as i32 - 1,
                        &mut size,
                    )
                };
                size.cx
            })
            .collect()
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.handle) };
    }
}

/// A 32-bit picture in memory with a drawing context for it.
pub struct Canvas {
    pub dc: HDC,
    pub bitmap: HBITMAP,
    original: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Canvas {
        let (width, height) = (width.max(1), height.max(1));
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let original = SelectObject(dc, bitmap);
            Canvas {
                dc,
                bitmap,
                original,
                bits: bits.cast(),
                width,
                height,
            }
        }
    }

    /// The pixels as `0xAARRGGBB`, row by row. Empty if Windows is out of
    /// graphics memory.
    pub fn pixels(&mut self) -> &mut [u32] {
        if self.bits.is_null() {
            return &mut [];
        }
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize)
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.original);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// A label and its value, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub slot: Slot,
    pub label: &'static str,
    pub label_width: i32,
    pub value: String,
}

/// Everything that decides what the window looks like.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: i32,
    pub height: i32,
    /// `0xRRGGBB`
    pub color: u32,
    pub right_align: bool,
    pub texts: Vec<Text>,
}

/// Turns a pixel of white text on black into premultiplied colour. Empty pixels
/// keep a barely visible trace, because Windows sends clicks on fully
/// transparent pixels to whatever is behind them.
fn tint(white_on_black: u32, color: u32) -> u32 {
    let sum: u32 = [0, 8, 16].iter().map(|s| white_on_black >> s & 0xff).sum();
    let a = (sum / 3).max(1);
    let part = |shift: u32| (((color >> shift & 0xff) * a + 127) / 255) << shift;
    a << 24 | part(16) | part(8) | part(0)
}

/// Draws the picture in memory, on a transparent background.
pub fn draw(picture: &Picture, font: &Font) -> Canvas {
    let mut canvas = Canvas::new(picture.width, picture.height);
    unsafe {
        SelectObject(canvas.dc, font.handle);
        SetBkMode(canvas.dc, TRANSPARENT as i32);
        SetTextColor(canvas.dc, 0x00ff_ffff);
    }
    let draw = |text: &str, slot: Slot, align: DRAW_TEXT_FORMAT| {
        let mut rect = RECT {
            left: slot.x,
            top: slot.y,
            right: slot.x + slot.width,
            bottom: slot.y + slot.height,
        };
        let flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_NOCLIP | align;
        unsafe { DrawTextW(canvas.dc, wide(text).as_ptr(), -1, &mut rect, flags) };
    };
    for t in &picture.texts {
        draw(t.label, t.slot, DT_LEFT);
        let value = Slot {
            x: t.slot.x + t.label_width,
            width: t.slot.width - t.label_width,
            ..t.slot
        };
        draw(
            &t.value,
            value,
            if picture.right_align {
                DT_RIGHT
            } else {
                DT_LEFT
            },
        );
    }
    for pixel in canvas.pixels() {
        *pixel = tint(*pixel, picture.color);
    }
    canvas
}

/// Puts the picture into a layered window. Returns whether Windows took it.
pub fn paint(window: HWND, picture: &Picture, font: &Font) -> bool {
    let canvas = draw(picture, font);
    let size = SIZE {
        cx: picture.width,
        cy: picture.height,
    };
    let origin = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        UpdateLayeredWindow(
            window,
            null_mut(),
            null(),
            &size,
            canvas.dc,
            &origin,
            0,
            &blend,
            ULW_ALPHA,
        ) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_blends_and_stays_clickable() {
        assert_eq!(tint(0x00ff_ffff, 0x0012_3456), 0xff12_3456);
        assert_eq!(tint(0, 0x00ff_ffff), 0x0101_0101);
        assert_eq!(tint(0, 0), 0x0100_0000);
        assert_eq!(tint(0x0080_8080, 0x00ff_0000), 0x8080_0000);
    }

    #[test]
    fn measures_text() {
        let font = Font::new(FontSpec {
            name: "Segoe UI".into(),
            points: 9,
            bold: false,
            dpi: 96,
        });
        let w = font.measure(["", "1", "11"].into_iter());
        assert!(w[0] == 0 && w[1] > 0 && w[2] > w[1]);
    }
}
