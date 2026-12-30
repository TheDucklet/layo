//! Compact, DPI-aware native Win32 floating OSD capsule (`EN→RU` or `RU`),
//! positioned cleanly top-right directly above the replaced word.
//! Zero GUI frameworks (~10 KB ARGB DIB), 0% CPU when hidden.

use crate::windows::context::{active_dpi_scale, caret_screen_rect, clamp_to_monitor, is_system_dark_mode};
use layo_core::config::OsdStyle;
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
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, PeekMessageW, RegisterClassW, SetWindowPos,
    ShowWindow, TranslateMessage, UpdateLayeredWindow, HWND_TOPMOST, MSG, PM_REMOVE, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

#[derive(Clone, Debug)]
struct OsdRequest {
    label: String,
    compact_width: i32,
    compact_height: i32,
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

    pub fn show(
        &self,
        from_badge: &str,
        to_badge: &str,
        is_undo: bool,
        style: OsdStyle,
        duration_ms: u32,
    ) {
        let (label, w, h) = match style {
            OsdStyle::Micro if !is_undo => (to_badge.to_string(), 32, 19),
            _ => {
                let arrow = if is_undo { "↩" } else { "→" };
                (format!("{}{}{}", from_badge, arrow, to_badge), 56, 20)
            }
        };
        let _ = self.tx.send(OsdRequest {
            label,
            compact_width: w,
            compact_height: h,
            duration_ms,
        });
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
        // Initialize STA COM once on the OSD thread so MSAA `AccessibleObjectFromWindow` always succeeds!
        let _ = CoInitializeEx(core::ptr::null(), COINIT_APARTMENTTHREADED as u32);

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
            56,
            20,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            hinst,
            core::ptr::null(),
        );
        if hwnd.is_null() {
            CoUninitialize();
            return;
        }

        let mut active: Option<(String, i32, i32, f32, Instant, u32, bool)> = None;

        loop {
            let mut msg: MSG = core::mem::zeroed();
            while PeekMessageW(&mut msg, core::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if active.is_none() {
                match rx.recv() {
                    Ok(req) => {
                        let dark = is_system_dark_mode();
                        let scale = active_dpi_scale();
                        let pw = (req.compact_width as f32 * scale).round() as i32;
                        let ph = (req.compact_height as f32 * scale).round() as i32;
                        position_top_right_of_word(hwnd, pw, ph);
                        active = Some((
                            req.label,
                            pw,
                            ph,
                            scale,
                            Instant::now(),
                            req.duration_ms.max(350),
                            dark,
                        ));
                    }
                    Err(_) => break,
                }
            } else {
                while let Ok(req) = rx.try_recv() {
                    let dark = is_system_dark_mode();
                    let scale = active_dpi_scale();
                    let pw = (req.compact_width as f32 * scale).round() as i32;
                    let ph = (req.compact_height as f32 * scale).round() as i32;
                    position_top_right_of_word(hwnd, pw, ph);
                    active = Some((
                        req.label,
                        pw,
                        ph,
                        scale,
                        Instant::now(),
                        req.duration_ms.max(350),
                        dark,
                    ));
                }
            }

            if let Some((ref label, pw, ph, scale, started, total_ms, dark)) = active {
                let elapsed = started.elapsed().as_millis() as u32;
                let fade_in = 60u32;
                let fade_out = 180u32;
                if elapsed >= total_ms {
                    ShowWindow(hwnd, SW_HIDE);
                    active = None;
                    continue;
                }
                let alpha = if elapsed < fade_in {
                    ((elapsed as f32 / fade_in as f32) * 238.0) as u8
                } else if elapsed > total_ms.saturating_sub(fade_out) {
                    let rem = total_ms.saturating_sub(elapsed);
                    ((rem as f32 / fade_out as f32) * 238.0) as u8
                } else {
                    238u8
                };

                render_pill(hwnd, pw, ph, scale, label, dark, alpha);
                thread::sleep(Duration::from_millis(16));
            }
        }

        CoUninitialize();
    }
}

/// Position the micro-capsule strictly top-right right above the replaced word's caret!
unsafe fn position_top_right_of_word(hwnd: HWND, pw: i32, ph: i32) {
    let (raw_x, raw_y) = if let Some(rc) = caret_screen_rect() {
        (rc.x + 4, rc.y - ph - 4)
    } else {
        (48, 48)
    };
    let (x, y) = clamp_to_monitor(raw_x, raw_y, pw, ph);
    SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        x,
        y,
        pw,
        ph,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
}

unsafe fn render_pill(
    hwnd: HWND,
    pw: i32,
    ph: i32,
    scale: f32,
    label: &str,
    dark: bool,
    global_alpha: u8,
) {
    let mem_dc = CreateCompatibleDC(core::ptr::null_mut());
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: pw,
            biHeight: -ph,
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
    let pixels = core::slice::from_raw_parts_mut(bits as *mut u32, (pw * ph) as usize);

    let (bg_r, bg_g, bg_b) = if dark { (24u8, 24u8, 28u8) } else { (252u8, 252u8, 253u8) };
    let (bd_r, bd_g, bd_b) = if dark { (68u8, 68u8, 76u8) } else { (208u8, 208u8, 216u8) };

    let half_w = pw as f32 * 0.5;
    let half_h = ph as f32 * 0.5;
    let radius = half_h;
    let inner_w = half_w - radius;
    let inner_h = half_h - radius;

    for y in 0..ph {
        for x in 0..pw {
            let px = (x as f32 + 0.5 - half_w).abs() - inner_w;
            let py = (y as f32 + 0.5 - half_h).abs() - inner_h;
            let dist =
                (px.max(0.0).powi(2) + py.max(0.0).powi(2)).sqrt() + px.max(py).min(0.0) - radius;

            if dist <= 0.5 {
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                let a = (cov * 245.0) as u32;
                let (r, g, b) = if dist > -1.1 {
                    (bd_r as u32, bd_g as u32, bd_b as u32)
                } else {
                    (bg_r as u32, bg_g as u32, bg_b as u32)
                };
                let pr = (r * a) / 255;
                let pg = (g * a) / 255;
                let pb = (b * a) / 255;
                pixels[(y * pw + x) as usize] = (a << 24) | (pr << 16) | (pg << 8) | pb;
            } else {
                pixels[(y * pw + x) as usize] = 0;
            }
        }
    }

    let font_name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
    let font_h = -(10.5 * scale).round() as i32;
    let hfont = CreateFontW(
        font_h,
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
    let old_font = SelectObject(mem_dc, hfont);
    SetBkMode(mem_dc, TRANSPARENT as i32);
    let txt_color: u32 = if dark { 0x00F4_F4F6 } else { 0x0018_181B };
    SetTextColor(mem_dc, txt_color);
    let wide: Vec<u16> = label.encode_utf16().collect();
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: pw,
        bottom: ph,
    };
    DrawTextW(
        mem_dc,
        wide.as_ptr(),
        wide.len() as i32,
        &mut rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    for y in 2..(ph - 2) {
        for x in 3..(pw - 3) {
            let p = &mut pixels[(y * pw + x) as usize];
            if (*p & 0xFF00_0000) == 0 && (*p & 0x00FF_FFFF) != 0 {
                *p |= 0xFF00_0000;
            }
        }
    }

    let size = SIZE { cx: pw, cy: ph };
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
    if !hfont.is_null() {
        DeleteObject(hfont);
    }
    SelectObject(mem_dc, old_bm);
    DeleteObject(hbm);
    DeleteDC(mem_dc);
}
