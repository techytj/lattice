//! The coloured frame around the focused window.
//!
//! Windows only lets an app recolour its own window borders, so Lattice draws its own
//! frame just outside the focused window. It's four thin click-through windows (top,
//! bottom, left, right) rather than one big one, so it costs almost no memory however
//! large the window is. The corners are anti-aliased and follow Windows 11's rounding.

use crate::layout::Rect;
use crate::win::wide;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmGetColorizationColor;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// What's currently drawn, so a plain move doesn't repaint.
#[derive(PartialEq, Clone, Copy)]
struct Look {
    w: i32,
    h: i32,
    thick: i32,
    radius: i32,
    rgb: (u8, u8, u8),
}

pub struct Border {
    pieces: [HWND; 4],
    /// The window it's drawn around, or null when hidden.
    pub target: HWND,
    look: Option<Look>,
    topmost: bool,
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

impl Border {
    pub fn new() -> Border {
        unsafe {
            let inst = GetModuleHandleW(null());
            let cls = wide("LatticeBorder");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: inst,
                lpszClassName: cls.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassExW(&wc);
            let make = || {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    cls.as_ptr(),
                    wide("Lattice border").as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    null_mut(),
                    null_mut(),
                    inst,
                    null(),
                )
            };
            Border { pieces: [make(), make(), make(), make()], target: null_mut(), look: None, topmost: false }
        }
    }

    pub fn hide(&mut self) {
        if !self.target.is_null() {
            for p in self.pieces {
                unsafe { ShowWindow(p, SW_HIDE) };
            }
            self.target = null_mut();
        }
    }

    /// Frame `target`, whose visible edges are `r`. `width` is in pixels at 100%.
    pub fn show(&mut self, target: HWND, r: Rect, scale: f32, width: i32, rgb: Option<(u8, u8, u8)>) {
        let thick = ((width as f32 * scale).round() as i32).max(1);
        let radius = if rounded_corners() { ((8.0 * scale).round() as i32).min(r.w / 2).min(r.h / 2).max(0) } else { 0 };
        let look = Look { w: r.w + 2 * thick, h: r.h + 2 * thick, thick, radius, rgb: rgb.unwrap_or_else(accent) };
        let (ox, oy) = (r.x - thick, r.y - thick);
        // Corner bands top and bottom, straight strips down the sides.
        let c = thick + radius;
        let mid = (look.h - 2 * c).max(0);
        let parts = [(0, 0, look.w, c), (0, look.h - c, look.w, c), (0, c, thick, mid), (look.w - thick, c, thick, mid)];
        let repaint = self.look != Some(look);
        let topmost = crate::win::ex_style(target) & WS_EX_TOPMOST != 0;
        unsafe {
            if self.topmost && !topmost {
                for p in self.pieces {
                    SetWindowPos(p, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
            let after = if topmost { HWND_TOPMOST } else { HWND_TOP };
            for (i, &(px, py, pw, ph)) in parts.iter().enumerate() {
                let w = self.pieces[i];
                if pw <= 0 || ph <= 0 {
                    ShowWindow(w, SW_HIDE);
                    continue;
                }
                if repaint {
                    paint(w, ox + px, oy + py, pw, ph, px, py, &look);
                }
                // Just above the window it frames (the top of its band), never activated.
                SetWindowPos(w, after, ox + px, oy + py, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
        }
        self.look = Some(look);
        self.topmost = topmost;
        self.target = target;
    }
}

/// Draw one piece of the frame: the part of the whole ring at (`px`, `py`) of size
/// `w` × `h`, placed on screen at (`x`, `y`).
unsafe fn paint(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, px: i32, py: i32, look: &Look) {
    let screen = GetDC(null_mut());
    let mem = CreateCompatibleDC(screen);
    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = -h;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    let mut bits: *mut c_void = null_mut();
    let dib = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if !dib.is_null() {
        let old = SelectObject(mem, dib);
        let buf = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
        let (fw, fh) = (look.w as f32, look.h as f32);
        let t = look.thick as f32;
        let ri = look.radius as f32;
        let ro = if look.radius > 0 { ri + t } else { 0.0 };
        let (r, g, b) = (look.rgb.0 as f32, look.rgb.1 as f32, look.rgb.2 as f32);
        for yy in 0..h {
            for xx in 0..w {
                let fx = (px + xx) as f32 + 0.5;
                let fy = (py + yy) as f32 + 0.5;
                let outer = rounded_rect_distance(fx, fy, fw / 2.0, fh / 2.0, fw / 2.0, fh / 2.0, ro);
                let inner = rounded_rect_distance(fx, fy, fw / 2.0, fh / 2.0, fw / 2.0 - t, fh / 2.0 - t, ri);
                let a = (0.5 - outer).clamp(0.0, 1.0) * (0.5 + inner).clamp(0.0, 1.0);
                let pm = |c: f32| (c * a).round() as u32;
                buf[(yy * w + xx) as usize] = ((a * 255.0).round() as u32) << 24 | pm(r) << 16 | pm(g) << 8 | pm(b);
            }
        }
        let pos = POINT { x, y };
        let size = SIZE { cx: w, cy: h };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        UpdateLayeredWindow(hwnd, screen, &pos, &size, mem, &src, 0, &blend, ULW_ALPHA);
        SelectObject(mem, old);
        DeleteObject(dib);
    }
    DeleteDC(mem);
    ReleaseDC(null_mut(), screen);
}

/// Signed distance from a point to a rounded rectangle centred at (cx, cy) with
/// half-size (hw, hh): negative inside.
fn rounded_rect_distance(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, radius: f32) -> f32 {
    let qx = (x - cx).abs() - (hw - radius);
    let qy = (y - cy).abs() - (hh - radius);
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius
}

/// The Windows accent colour (Settings > Personalisation > Colours).
pub fn accent() -> (u8, u8, u8) {
    let mut v: u32 = 0;
    let mut size = 4u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(r"Software\Microsoft\Windows\DWM").as_ptr(),
            wide("AccentColor").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut v as *mut u32 as *mut c_void,
            &mut size,
        )
    } == 0;
    if ok {
        // Stored as 0xAABBGGRR.
        return (v as u8, (v >> 8) as u8, (v >> 16) as u8);
    }
    let (mut c, mut opaque) = (0u32, 0i32);
    if unsafe { DwmGetColorizationColor(&mut c, &mut opaque) } == 0 {
        return ((c >> 16) as u8, (c >> 8) as u8, c as u8);
    }
    (0x00, 0x78, 0xD4)
}

/// Windows 11 rounds window corners; Windows 10 doesn't.
fn rounded_corners() -> bool {
    static WIN11: OnceLock<bool> = OnceLock::new();
    *WIN11.get_or_init(|| {
        let mut buf = [0u16; 16];
        let mut size = (buf.len() * 2) as u32;
        let ok = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion").as_ptr(),
                wide("CurrentBuildNumber").as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                buf.as_mut_ptr() as *mut c_void,
                &mut size,
            )
        } == 0;
        let build: u32 = String::from_utf16_lossy(&buf).trim_end_matches('\0').parse().unwrap_or(0);
        ok && build >= 22000
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_inside_and_outside() {
        assert!(rounded_rect_distance(50.0, 50.0, 50.0, 50.0, 40.0, 40.0, 8.0) < 0.0);
        assert!((rounded_rect_distance(95.0, 50.0, 50.0, 50.0, 40.0, 40.0, 8.0) - 5.0).abs() < 0.01);
        // The corner is cut by the radius.
        assert!(rounded_rect_distance(89.5, 89.5, 50.0, 50.0, 40.0, 40.0, 8.0) > 0.0);
    }

    #[test]
    fn accent_is_readable() {
        let _ = accent();
    }
}
