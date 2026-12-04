//! The little rounded "Tile" / "Monocle" badge shown when something changes.
//! Rendered into a 32-bit premultiplied bitmap (anti-aliased corners and text),
//! shown with UpdateLayeredWindow, then faded out.

use crate::win::{wide, Monitor};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TIMER_HOLD: usize = 1;
const TIMER_FADE: usize = 2;
const HOLD_MS: u32 = 850;
const FADE_STEPS: u32 = 10;

pub struct Osd {
    hwnd: HWND,
}

thread_local! {
    static FADE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wp == TIMER_HOLD => {
            KillTimer(h, TIMER_HOLD);
            FADE.with(|f| f.set(FADE_STEPS));
            SetTimer(h, TIMER_FADE, 16, None);
            0
        }
        WM_TIMER if wp == TIMER_FADE => {
            let left = FADE.with(|f| {
                let v = f.get().saturating_sub(1);
                f.set(v);
                v
            });
            if left == 0 {
                KillTimer(h, TIMER_FADE);
                ShowWindow(h, SW_HIDE);
            } else {
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: (255 * left / FADE_STEPS) as u8,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(h, null_mut(), null(), null(), null_mut(), null(), 0, &blend, ULW_ALPHA);
            }
            0
        }
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

impl Osd {
    pub fn new() -> Osd {
        unsafe {
            let inst = GetModuleHandleW(null());
            let cls = wide("LatticeOSD");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: inst,
                lpszClassName: cls.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassExW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                cls.as_ptr(),
                wide("Lattice").as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                inst,
                null(),
            );
            Osd { hwnd }
        }
    }

    pub fn show(&self, text: &str, mon: &Monitor) {
        unsafe { self.render(text, mon) };
    }

    unsafe fn render(&self, text: &str, mon: &Monitor) {
        let s = mon.scale.max(0.5);
        let font_px = (21.0 * s).round() as i32;
        let screen = GetDC(null_mut());
        let mem = CreateCompatibleDC(screen);
        let face = wide("Segoe UI Variable Display");
        let font = CreateFontW(
            -font_px, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 4, /* ANTIALIASED_QUALITY: grey AA we can reuse as alpha */
            0, face.as_ptr(),
        );
        let old_font = SelectObject(mem, font);
        let wtext: Vec<u16> = text.encode_utf16().collect();
        let mut ext = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(mem, wtext.as_ptr(), wtext.len() as i32, &mut ext);

        let h = (60.0 * s).round() as i32;
        let w = (ext.cx + (56.0 * s) as i32).max((200.0 * s) as i32);
        let radius = (14.0 * s) as f32;

        // 32bpp top-down DIB.
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = null_mut();
        let dib = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if dib.is_null() {
            SelectObject(mem, old_font);
            DeleteObject(font);
            DeleteDC(mem);
            ReleaseDC(null_mut(), screen);
            return;
        }
        let old_bmp = SelectObject(mem, dib);
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);

        // Pass 1: white text on black gives us a coverage mask.
        px.fill(0);
        SetBkMode(mem, TRANSPARENT as _);
        SetTextColor(mem, 0x00FF_FFFF);
        let mut rc = RECT { left: 0, top: 0, right: w, bottom: h };
        let mut wbuf = wtext.clone();
        DrawTextW(mem, wbuf.as_mut_ptr(), wbuf.len() as i32, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        GdiFlush();

        // Pass 2: compose a rounded dark card with a hairline border, text on top.
        let (bg_r, bg_g, bg_b) = (24.0f32, 24.0, 28.0);
        let card_alpha = 0.92f32;
        let border = 1.0 * s;
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                let t = (px[i] & 0xFF) as f32 / 255.0;
                // Signed distance to the rounded rectangle (negative inside).
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let qx = (fx - w as f32 / 2.0).abs() - (w as f32 / 2.0 - radius);
                let qy = (fy - h as f32 / 2.0).abs() - (h as f32 / 2.0 - radius);
                let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
                let d = outside + qx.max(qy).min(0.0) - radius;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    px[i] = 0;
                    continue;
                }
                // Light rim just inside the edge.
                let rim = (1.0 - (-d - border).clamp(0.0, 1.0)) * 0.10;
                let base = |c: f32| c + (255.0 - c) * rim;
                let r = base(bg_r) * (1.0 - t) + 255.0 * t;
                let g = base(bg_g) * (1.0 - t) + 255.0 * t;
                let b = base(bg_b) * (1.0 - t) + 255.0 * t;
                let a = cov * card_alpha.max(t);
                let pm = |c: f32| (c * a).round().clamp(0.0, 255.0) as u32;
                px[i] = ((a * 255.0).round() as u32) << 24 | pm(r) << 16 | pm(g) << 8 | pm(b);
            }
        }

        // Centre near the bottom of the monitor, above the taskbar.
        let wa = mon.work;
        let pos = POINT { x: wa.x + (wa.w - w) / 2, y: wa.y + wa.h - h - (64.0 * s) as i32 };
        let size = SIZE { cx: w, cy: h };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(self.hwnd, screen, &pos, &size, mem, &src, 0, &blend, ULW_ALPHA);
        SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        KillTimer(self.hwnd, TIMER_FADE);
        SetTimer(self.hwnd, TIMER_HOLD, HOLD_MS, None);

        SelectObject(mem, old_bmp);
        SelectObject(mem, old_font);
        DeleteObject(dib);
        DeleteObject(font);
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
    }
}
