//! Sleek macOS Sonoma-style floating micro-bubble (`EN→RU` or `RU`),
//! floating top-right directly above the replaced word with:
//! - True smooth premultiplied anti-aliased text (zero jagged GDI fringes!)
//! - Soft subtle drop shadow + 1px inner glass rim
//! - Automatic theme sync (respects System/Light/Dark + samples active editor luminance!)
//! - Gentle 3px float-up fade animation, compact 44×17 px size, 128 KB thread stack, 0% idle CPU.

use crate::windows::context::{
    active_dpi_scale, caret_screen_rect, clamp_to_monitor, is_system_dark_mode, sample_is_dark_at,
};
use layo_core::config::OsdStyle;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
    SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE,
    DT_VCENTER, FW_SEMIBOLD, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, PeekMessageW, RegisterClassW, SetWindowPos,
    ShowWindow, TranslateMessage, UpdateLayeredWindow, HWND_TOPMOST, MSG, PM_REMOVE, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const SHADOW_PAD: i32 = 5;

#[derive(Clone, Debug)]
struct OsdRequest {
    label: String,
    pill_w: i32,
    pill_h: i32,
    theme: String,
    duration_ms: u32,
}

#[derive(Clone)]
pub struct OsdController {
    tx: Sender<OsdRequest>,
}

impl OsdController {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<OsdRequest>();
        let _ = thread::Builder::new()
            .name("layo-osd".into())
            .stack_size(128 * 1024)
            .spawn(move || osd_thread_main(rx));
        Self { tx }
    }

    pub fn show(
        &self,
        from_badge: &str,
        to_badge: &str,
        is_undo: bool,
        style: OsdStyle,
        theme: &str,
        duration_ms: u32,
    ) {
        let (label, w, h) = if from_badge == to_badge {
            // e.g. CapsLock fix ("Aa")
            (to_badge.to_string(), 28, 17)
        } else {
            match style {
                OsdStyle::Micro if !is_undo => (to_badge.to_string(), 28, 17),
                _ => {
                    let arrow = if is_undo { "↩" } else { "→" };
                    (format!("{}{}{}", from_badge, arrow, to_badge), 46, 17)
                }
            }
        };
        let _ = self.tx.send(OsdRequest {
            label,
            pill_w: w,
            pill_h: h,
            theme: theme.to_string(),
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

struct ActiveBubble {
    label: String,
    base_x: i32,
    base_y: i32,
    canvas_w: i32,
    canvas_h: i32,
    pad: i32,
    scale: f32,
    started: Instant,
    total_ms: u32,
    dark: bool,
}

fn osd_thread_main(rx: Receiver<OsdRequest>) {
    unsafe {
        let hinst = GetModuleHandleW(core::ptr::null());
        let class_name: Vec<u16> = "LayoSonomaBubbleClass\0".encode_utf16().collect();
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
            27,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            hinst,
            core::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }

        let mut active: Option<ActiveBubble> = None;

        let setup_bubble = |req: OsdRequest| -> ActiveBubble {
            let scale = active_dpi_scale();
            let pw = (req.pill_w as f32 * scale).round() as i32;
            let ph = (req.pill_h as f32 * scale).round() as i32;
            let pad = (SHADOW_PAD as f32 * scale).round() as i32;
            let cw = pw + pad * 2;
            let ch = ph + pad * 2;

            let caret = caret_screen_rect();
            // Position strictly top-right right above the replaced word's caret!
            let (raw_x, raw_y) = if let Some(rc) = caret {
                (rc.x + 3 - pad, rc.y - ph - 4 - pad)
            } else {
                (48, 48)
            };
            let (bx, by) = clamp_to_monitor(raw_x, raw_y, cw, ch);

            let dark = match req.theme.as_str() {
                "dark" => true,
                "light" => false,
                _ => {
                    // Auto-sync to actual background behind caret (so dark Discord on light Windows gets a dark bubble!)
                    caret
                        .and_then(|rc| sample_is_dark_at(rc.x + 6, rc.y + (rc.height / 2)))
                        .unwrap_or_else(is_system_dark_mode)
                }
            };

            ActiveBubble {
                label: req.label,
                base_x: bx,
                base_y: by,
                canvas_w: cw,
                canvas_h: ch,
                pad,
                scale,
                started: Instant::now(),
                total_ms: req.duration_ms.max(380),
                dark,
            }
        };

        loop {
            let mut msg: MSG = core::mem::zeroed();
            while PeekMessageW(&mut msg, core::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if active.is_none() {
                match rx.recv() {
                    Ok(req) => active = Some(setup_bubble(req)),
                    Err(_) => break,
                }
            } else {
                while let Ok(req) = rx.try_recv() {
                    active = Some(setup_bubble(req));
                }
            }

            if let Some(ref b) = active {
                let elapsed = b.started.elapsed().as_millis() as u32;
                let fade_in = 85u32;
                let fade_out = 200u32;
                if elapsed >= b.total_ms {
                    ShowWindow(hwnd, SW_HIDE);
                    active = None;
                    continue;
                }

                // Smooth ease-out float-up (3px) + opacity fade
                let (alpha, y_offset) = if elapsed < fade_in {
                    let t = elapsed as f32 / fade_in as f32;
                    let ease = 1.0 - (1.0 - t).powi(3);
                    ((ease * 246.0) as u8, ((1.0 - ease) * 3.0 * b.scale).round() as i32)
                } else if elapsed > b.total_ms.saturating_sub(fade_out) {
                    let rem = b.total_ms.saturating_sub(elapsed) as f32 / fade_out as f32;
                    let ease = rem * rem;
                    ((ease * 246.0) as u8, 0)
                } else {
                    (246u8, 0)
                };

                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    b.base_x,
                    b.base_y + y_offset,
                    b.canvas_w,
                    b.canvas_h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                render_sonoma_bubble(hwnd, b, alpha);
                thread::sleep(Duration::from_millis(16));
            }
        }
    }
}

/// Renders a velvety-smooth macOS Sonoma-style bubble with soft drop shadow & crisp AA text.
/// Zero jagged fringes: text is rendered onto solid pill background BEFORE premultiplying SDF alpha!
unsafe fn render_sonoma_bubble(hwnd: HWND, b: &ActiveBubble, global_alpha: u8) {
    let cw = b.canvas_w;
    let ch = b.canvas_h;
    let pad = b.pad;
    let pw = cw - pad * 2;
    let ph = ch - pad * 2;

    let mem_dc = CreateCompatibleDC(core::ptr::null_mut());
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: cw,
            biHeight: -ch,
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
    let pixels = core::slice::from_raw_parts_mut(bits as *mut u32, (cw * ch) as usize);

    // Authentic Sonoma Bubble palette (frosted dark graphite vs crisp pearl white)
    let (bg_r, bg_g, bg_b) = if b.dark { (32u8, 32u8, 37u8) } else { (252u8, 252u8, 254u8) };
    let (bd_r, bd_g, bd_b) = if b.dark { (74u8, 74u8, 84u8) } else { (210u8, 210u8, 220u8) };
    let txt_color: u32 = if b.dark { 0x00F4_F4F7 } else { 0x0018_181B }; // BGR for GDI

    // Step 1: Pre-fill canvas with opaque background color so GDI anti-aliases glyphs cleanly!
    let bg_bgr = ((bg_r as u32) << 16) | ((bg_g as u32) << 8) | (bg_b as u32);
    for p in pixels.iter_mut() {
        *p = bg_bgr;
    }

    // Step 2: Render crisp anti-aliased text centered inside the pill rect
    let font_name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
    let font_h = -(9.5 * b.scale).round() as i32;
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
        ANTIALIASED_QUALITY as u32,
        0,
        font_name.as_ptr(),
    );
    let old_font = SelectObject(mem_dc, hfont);
    SetBkMode(mem_dc, TRANSPARENT as i32);
    SetTextColor(mem_dc, txt_color);
    let wide: Vec<u16> = b.label.encode_utf16().collect();
    let mut rc = RECT {
        left: pad,
        top: pad - 1,
        right: pad + pw,
        bottom: pad + ph,
    };
    DrawTextW(
        mem_dc,
        wide.as_ptr(),
        wide.len() as i32,
        &mut rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    // Step 3: Apply smooth rounded-pill SDF + 1px rim + soft drop shadow + true premultiplication!
    let cx = cw as f32 * 0.5;
    let cy = ch as f32 * 0.5;
    let radius = ph as f32 * 0.5;
    let inner_w = (pw as f32 * 0.5 - radius).max(0.0);
    let inner_h = (ph as f32 * 0.5 - radius).max(0.0);
    let shadow_spread = (pad as f32).max(3.0);

    for y in 0..ch {
        for x in 0..cw {
            let fx = x as f32 + 0.5 - cx;
            let fy = y as f32 + 0.5 - cy;
            let px = fx.abs() - inner_w;
            let py = fy.abs() - inner_h;
            let dist =
                (px.max(0.0).powi(2) + py.max(0.0).powi(2)).sqrt() + px.max(py).min(0.0) - radius;

            let idx = (y * cw + x) as usize;
            if dist <= 0.5 {
                // Inside pill (with sub-pixel AA edge)
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                let a = (cov * 244.0) as u32;
                let (r, g, bl) = if dist > -(1.0 * b.scale) {
                    (bd_r as u32, bd_g as u32, bd_b as u32)
                } else {
                    let raw = pixels[idx];
                    ((raw >> 16) & 0xFF, (raw >> 8) & 0xFF, raw & 0xFF)
                };
                let pr = (r * a) / 255;
                let pg = (g * a) / 255;
                let pb = (bl * a) / 255;
                pixels[idx] = (a << 24) | (pr << 16) | (pg << 8) | pb;
            } else {
                // Soft drop shadow (slightly shifted down by 1px for natural elevation)
                let sfy = (y as f32 + 0.5 - (cy + 1.0 * b.scale)).abs() - inner_h;
                let sdist = (px.max(0.0).powi(2) + sfy.max(0.0).powi(2)).sqrt()
                    + px.max(sfy).min(0.0)
                    - radius;
                if sdist > 0.0 && sdist < shadow_spread {
                    let t = 1.0 - (sdist / shadow_spread);
                    let max_sa = if b.dark { 78.0 } else { 44.0 };
                    let sa = (t * t * max_sa) as u32;
                    pixels[idx] = sa << 24; // premultiplied black shadow (RGB=0, A=sa)
                } else {
                    pixels[idx] = 0;
                }
            }
        }
    }

    let size = SIZE { cx: cw, cy: ch };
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
