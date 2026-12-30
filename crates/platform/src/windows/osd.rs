//! Ultra-lightweight native Win32 floating OSD capsule (`EN → RU` / `RU ↩ EN`).
//! Uses a single pre-created layered topmost non-activating click-through window
//! rendered into a 32-bit ARGB DIB section (~14 KB, zero external GUI frameworks).

use crate::windows::context::{caret_screen_rect, is_system_dark_mode};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
    SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CLEARTYPE_QUALITY, DIB_RGB_COLORS, DT_CENTER,
    DT_SINGLELINE, DT_VCENTER, FW_SEMIBOLD, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, PeekMessageW, RegisterClassW, SetWindowPos,
    ShowWindow, TranslateMessage, UpdateLayeredWindow, HWND_TOPMOST, MSG, PM_REMOVE, SWP_NOACTIVATE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const PILL_W: i32 = 96;
const PILL_H: i32 = 28;
const CORNER_R: f32 = 14.0;

#[derive(Clone, Debug)]
struct OsdRequest {
    label: String,
    duration_ms: u32,
}

#[derive(Clone)]
pub struct OsdController {
    tx: Sender<OsdRequest>,
}

impl OsdController {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<OsdRequest>();
        thread::Builder::new()
            .name("layo-osd".into())
            .spawn(move || osd_thread_main(rx))
            .ok();
        Self { tx }
    }

    pub fn show(&self, from_badge: &str, to_badge: &str, is_undo: bool, duration_ms: u32) {
        let arrow = if is_undo { "↩" } else { "→" };
        let label = format!("{} {} {}", from_badge, arrow, to_badge);
        let _ = self.tx.send(OsdRequest { label, duration_ms });
    }
}

unsafe extern "system" fn osd_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn osd_thread_main(rx: Receiver<OsdRequest>) {
    unsafe {
        let hinst = GetModuleHandleW(core::ptr::null());
        let class_name: Vec<u16> = "LayoOsdCapsuleClass\0".encode_utf16().collect();
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(osd_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: core::ptr::null_mut(),
            hCursor: core::ptr::null_mut(),
            hbrBackground: core::ptr::null_mut(),
            lpszMenuName: core::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_POPUP,
            0,
            0,
            PILL_W,
            PILL_H,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            hinst,
            core::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }

        let font_name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
        let hfont = CreateFontW(
            -13,
            0,
            0,
            0,
            FW_SEMIBOLD as i32,
            0,
            0,
            0,
            0,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            font_name.as_ptr(),
        );

        let mut active: Option<(String, Instant, u32, bool)> = None;

        loop {
            // Drain any Windows messages for this hidden/layered window
            let mut msg: MSG = core::mem::zeroed();
            while PeekMessageW(&mut msg, core::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if active.is_none() {
                // Sleep with 0% CPU until an OSD request arrives
                match rx.recv() {
                    Ok(req) => {
                        let dark = is_system_dark_mode();
                        position_near_caret(hwnd);
                        active = Some((req.label, Instant::now(), req.duration_ms.max(400), dark));
                    }
                    Err(_) => break,
                }
            } else {
                // Check if a newer OSD request superseded the current one
                while let Ok(req) = rx.try_recv() {
                    let dark = is_system_dark_mode();
                    position_near_caret(hwnd);
                    active = Some((req.label, Instant::now(), req.duration_ms.max(400), dark));
                }
            }

            if let Some((ref label, started, total_ms, dark)) = active {
                let elapsed = started.elapsed().as_millis() as u32;
                let fade_in = 70u32;
                let fade_out = 200u32;
                if elapsed >= total_ms {
                    ShowWindow(hwnd, SW_HIDE);
                    active = None;
                    continue;
                }
                let alpha = if elapsed < fade_in {
                    ((elapsed as f32 / fade_in as f32) * 240.0) as u8
                } else if elapsed > total_ms.saturating_sub(fade_out) {
                    let rem = total_ms.saturating_sub(elapsed);
                    ((rem as f32 / fade_out as f32) * 240.0) as u8
                } else {
                    240u8
                };

                render_pill(hwnd, hfont, label, dark, alpha);
                thread::sleep(Duration::from_millis(16));
            }
        }

        if !hfont.is_null() {
            DeleteObject(hfont);
        }
    }
}

unsafe fn position_near_caret(hwnd: HWND) {
    let (x, y) = if let Some(rc) = caret_screen_rect() {
        ((rc.x - 8).max(8), (rc.y - PILL_H - 8).max(8))
    } else {
        (32, 32)
    };
    SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        x,
        y,
        PILL_W,
        PILL_H,
        SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
    );
}

/// Render an anti-aliased monochrome rounded pill with crisp centered text into a 32-bit ARGB DIB.
unsafe fn render_pill(hwnd: HWND, hfont: *mut core::ffi::c_void, label: &str, dark: bool, global_alpha: u8) {
    let mem_dc = CreateCompatibleDC(core::ptr::null_mut());
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: PILL_W,
            biHeight: -PILL_H, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB as u32,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [core::mem::zeroed()],
    };

    let mut bits: *mut core::ffi::c_void = core::ptr::null_mut();
    let hbm = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, core::ptr::null_mut(), 0);
    if hbm.is_null() || bits.is_null() {
        DeleteDC(mem_dc);
        return;
    }

    let old_bm = SelectObject(mem_dc, hbm);
    let pixels = core::slice::from_raw_parts_mut(bits as *mut u32, (PILL_W * PILL_H) as usize);

    // Neutral, authentic non-AI palette matching Windows 11 / macOS Sonoma capsules
    let (bg_r, bg_g, bg_b) = if dark { (28u8, 28u8, 32u8) } else { (252u8, 252u8, 253u8) };
    let (bd_r, bd_g, bd_b) = if dark { (68u8, 68u8, 76u8) } else { (212u8, 212u8, 218u8) };

    let half_w = PILL_W as f32 * 0.5;
    let half_h = PILL_H as f32 * 0.5;
    let inner_w = half_w - CORNER_R;
    let inner_h = half_h - CORNER_R;

    for y in 0..PILL_H {
        for x in 0..PILL_W {
            let px = (x as f32 + 0.5 - half_w).abs() - inner_w;
            let py = (y as f32 + 0.5 - half_h).abs() - inner_h;
            let dist = (px.max(0.0).powi(2) + py.max(0.0).powi(2)).sqrt() + px.max(py).min(0.0) - CORNER_R;

            if dist <= 0.5 {
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                let a = (cov * 245.0) as u32;
                let (r, g, b) = if dist > -1.2 {
                    (bd_r as u32, bd_g as u32, bd_b as u32)
                } else {
                    (bg_r as u32, bg_g as u32, bg_b as u32)
                };
                // Premultiplied BGRA
                let pr = (r * a) / 255;
                let pg = (g * a) / 255;
                let pb = (b * a) / 255;
                pixels[(y * PILL_W + x) as usize] = (a << 24) | (pr << 16) | (pg << 8) | pb;
            } else {
                pixels[(y * PILL_W + x) as usize] = 0;
            }
        }
    }

    // Draw crisp centered label via GDI
    let old_font = SelectObject(mem_dc, hfont);
    SetBkMode(mem_dc, TRANSPARENT as i32);
    let txt_color: u32 = if dark { 0x00F4_F4F6 } else { 0x0018_181B };
    SetTextColor(mem_dc, txt_color);
    let wide: Vec<u16> = label.encode_utf16().collect();
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: PILL_W,
        bottom: PILL_H,
    };
    DrawTextW(
        mem_dc,
        wide.as_ptr(),
        wide.len() as i32,
        &mut rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    // GDI DrawText clears alpha channel on pixels it touches; restore full opacity inside pill interior
    for y in 2..(PILL_H - 2) {
        for x in 4..(PILL_W - 4) {
            let p = &mut pixels[(y * PILL_W + x) as usize];
            if (*p & 0xFF00_0000) == 0 && (*p & 0x00FF_FFFF) != 0 {
                *p |= 0xFF00_0000;
            }
        }
    }

    let size = SIZE { cx: PILL_W, cy: PILL_H };
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: global_alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };

    UpdateLayeredWindow(
        hwnd,
        core::ptr::null_mut(),
        core::ptr::null(),
        &size,
        mem_dc,
        &pt_src,
        0,
        &blend,
        ULW_ALPHA,
    );

    SelectObject(mem_dc, old_font);
    SelectObject(mem_dc, old_bm);
    DeleteObject(hbm);
    DeleteDC(mem_dc);
}
