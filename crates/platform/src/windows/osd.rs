//! Visual feedback layer for Layo v0.4 on Windows:
//! 1. **1–2px Screen-Edge Ambient Flash** (`IndicatorStyle::EdgeGlow`, default!):
//!    - 4 ultra-thin click-through layered border strips (Top, Bottom, Left, Right) around the active monitor
//!    - Uses only ~48 KB of transient DIB pixels (vs 33 MB for a full-screen 4K DIB!) and frees immediately on hide
//!    - Semantic colors: Emerald Green (layout switch), Coral Red (Undo), Luminous White (snippet / typo / auto-cap)
//!    - Snappy 260 ms bloom-and-fade animation driven by non-blocking `GetMessageW` + `SetTimer`
//! 2. **Optional Sonoma Micro-Bubble** (`IndicatorStyle::Bubble` or `Both`):
//!    - Anti-aliased `46×17 px` pill (`EN→RU` or `RU`) floating top-right above the caret
//!    - Zero stale-frame flash, multi-monitor safe, calls `trim_memory()` when idle.

use crate::windows::context::{
    active_dpi_scale, caret_screen_rect, clamp_to_monitor_anchored, is_system_dark_mode,
    sample_is_dark_at, trim_memory,
};
use layo_core::config::{IndicatorStyle, OsdStyle};
use layo_core::engine::FeedbackKind;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
    GetMonitorInfoW, MonitorFromWindow, SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA,
    AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, FW_SEMIBOLD, HBITMAP, HDC, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, TRANSPARENT,
};
use windows_sys::Win32::System::Com::CoUninitialize;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetMessageW, KillTimer,
    PostMessageW, RegisterClassW, SetTimer, SetWindowPos, ShowWindow, TranslateMessage,
    UpdateLayeredWindow, HWND_TOPMOST, MSG, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE,
    ULW_ALPHA, WM_APP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const SHADOW_PAD: i32 = 5;
const WM_OSD_SHOW: u32 = WM_APP + 11;
const TIMER_ANIM: usize = 1;

#[derive(Clone, Debug)]
struct VisualRequest {
    indicator_style: IndicatorStyle,
    feedback: FeedbackKind,
    show_bubble: bool,
    label: String,
    pill_w: i32,
    pill_h: i32,
    theme: String,
    duration_ms: u32,
}

#[derive(Clone)]
pub struct OsdController {
    pending: Arc<Mutex<Option<VisualRequest>>>,
    hwnd: Arc<std::sync::atomic::AtomicUsize>,
}

/// Trigger a live visual indicator preview from the Settings UI process (even if daemon isn't running).
pub fn preview_indicator(
    indicator_style: IndicatorStyle,
    osd_style: OsdStyle,
    theme: &str,
    duration_ms: u32,
) {
    use std::sync::OnceLock;
    static PREVIEW_OSD: OnceLock<OsdController> = OnceLock::new();
    let ctrl = PREVIEW_OSD.get_or_init(|| {
        let c = OsdController::spawn();
        // Brief wait once so the hidden overlay HWND registers before first preview post
        std::thread::sleep(std::time::Duration::from_millis(25));
        c
    });
    ctrl.show(
        "EN",
        "RU",
        FeedbackKind::LayoutSwitch,
        indicator_style,
        osd_style,
        theme,
        duration_ms,
    );
}

impl OsdController {
    pub fn spawn() -> Self {
        let pending = Arc::new(Mutex::new(None));
        let hwnd = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let p_clone = pending.clone();
        let h_clone = hwnd.clone();
        let _ = thread::Builder::new()
            .name("layo-osd".into())
            .stack_size(256 * 1024)
            .spawn(move || osd_thread_main(p_clone, h_clone));
        Self { pending, hwnd }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &self,
        from_badge: &str,
        to_badge: &str,
        feedback: FeedbackKind,
        indicator_style: IndicatorStyle,
        osd_style: OsdStyle,
        theme: &str,
        duration_ms: u32,
    ) {
        if indicator_style == IndicatorStyle::None {
            return;
        }
        let is_undo = feedback == FeedbackKind::Undo;
        let show_bubble = indicator_style.uses_bubble()
            && (from_badge != to_badge || is_undo || to_badge == "Aa");
        let (label, w, h) = if from_badge == to_badge {
            (to_badge.to_string(), 28, 17)
        } else {
            match osd_style {
                OsdStyle::Micro if !is_undo => (to_badge.to_string(), 28, 17),
                _ => {
                    let arrow = if is_undo { "↩" } else { "→" };
                    (format!("{}{}{}", from_badge, arrow, to_badge), 46, 17)
                }
            }
        };
        if let Ok(mut guard) = self.pending.lock() {
            *guard = Some(VisualRequest {
                indicator_style,
                feedback,
                show_bubble,
                label,
                pill_w: w,
                pill_h: h,
                theme: theme.to_string(),
                duration_ms,
            });
        }
        let h = self.hwnd.load(std::sync::atomic::Ordering::Acquire) as HWND;
        if !h.is_null() {
            unsafe {
                PostMessageW(h, WM_OSD_SHOW, 0, 0);
            }
        }
    }
}

struct CachedSurface {
    mem_dc: HDC,
    hbm: HBITMAP,
    old_bm: *mut core::ffi::c_void,
    cw: i32,
    ch: i32,
}

impl Drop for CachedSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.is_null() {
                SelectObject(self.mem_dc, self.old_bm);
                if !self.hbm.is_null() {
                    DeleteObject(self.hbm);
                }
                DeleteDC(self.mem_dc);
            }
        }
    }
}

struct ActiveBubble {
    base_x: i32,
    base_y: i32,
    scale: f32,
    started: Instant,
    total_ms: u32,
    surface: CachedSurface,
    visible: bool,
    last_frame: Option<(u8, i32)>,
}

struct EdgeStrip {
    x: i32,
    y: i32,
    surface: CachedSurface,
}

struct ActiveEdgeGlow {
    started: Instant,
    total_ms: u32,
    /// Top, Bottom, Left, Right strips
    strips: [EdgeStrip; 4],
    visible: bool,
    last_alpha: Option<u8>,
}

struct OsdThreadState {
    pending: Arc<Mutex<Option<VisualRequest>>>,
    edge_hwnds: [HWND; 4],
    active_bubble: Option<ActiveBubble>,
    active_edge: Option<ActiveEdgeGlow>,
}

thread_local! {
    static OSD_STATE: RefCell<Option<OsdThreadState>> = const { RefCell::new(None) };
}

unsafe extern "system" fn osd_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_OSD_SHOW => {
            OSD_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    let req = st.pending.lock().ok().and_then(|mut g| g.take());
                    if let Some(req) = req {
                        // Hide previous visuals cleanly if switching styles mid-animation
                        if !req.show_bubble && st.active_bubble.is_some() {
                            ShowWindow(hwnd, SW_HIDE);
                            st.active_bubble = None;
                        }
                        if !req.indicator_style.uses_edge_glow() && st.active_edge.is_some() {
                            for &eh in &st.edge_hwnds {
                                if !eh.is_null() {
                                    ShowWindow(eh, SW_HIDE);
                                }
                            }
                            st.active_edge = None;
                        }

                        if req.indicator_style.uses_edge_glow() {
                            st.active_edge = build_active_edge_glow(req.feedback);
                        }
                        if req.show_bubble {
                            st.active_bubble = build_active_bubble(&req);
                        }

                        if st.active_edge.is_some() || st.active_bubble.is_some() {
                            tick_visuals(hwnd, st);
                            SetTimer(hwnd, TIMER_ANIM, 16, None);
                        }
                    }
                }
            });
            0
        }
        WM_TIMER if wparam == TIMER_ANIM => {
            OSD_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    tick_visuals(hwnd, st);
                }
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn tick_visuals(bubble_hwnd: HWND, st: &mut OsdThreadState) {
    // 1. Tick 1–2px Screen-Edge Glow
    if let Some(ref mut edge) = st.active_edge {
        let elapsed = edge.started.elapsed().as_millis() as u32;
        if elapsed >= edge.total_ms {
            for &eh in &st.edge_hwnds {
                if !eh.is_null() {
                    ShowWindow(eh, SW_HIDE);
                }
            }
            st.active_edge = None;
        } else {
            let fade_in = 32u32;
            let fade_out = 135u32;
            let peak_alpha = 232.0f32;
            let alpha = if elapsed < fade_in {
                let t = elapsed as f32 / fade_in as f32;
                let ease = 1.0 - (1.0 - t).powi(2);
                (ease * peak_alpha) as u8
            } else if elapsed > edge.total_ms.saturating_sub(fade_out) {
                let rem = edge.total_ms.saturating_sub(elapsed) as f32 / fade_out as f32;
                (rem * rem * peak_alpha) as u8
            } else {
                peak_alpha as u8
            };

            if edge.last_alpha != Some(alpha) {
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let pt_src = POINT { x: 0, y: 0 };
                for (idx, strip) in edge.strips.iter().enumerate() {
                    let eh = st.edge_hwnds[idx];
                    if eh.is_null() {
                        continue;
                    }
                    let pt_dst = POINT { x: strip.x, y: strip.y };
                    let size = SIZE {
                        cx: strip.surface.cw,
                        cy: strip.surface.ch,
                    };
                    UpdateLayeredWindow(
                        eh,
                        core::ptr::null_mut(),
                        &pt_dst,
                        &size,
                        strip.surface.mem_dc,
                        &pt_src,
                        0,
                        &blend,
                        ULW_ALPHA,
                    );
                    if !edge.visible {
                        SetWindowPos(
                            eh,
                            HWND_TOPMOST,
                            pt_dst.x,
                            pt_dst.y,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
                        );
                    }
                }
                edge.visible = true;
                edge.last_alpha = Some(alpha);
            }
        }
    }

    // 2. Tick Optional Sonoma Bubble
    if let Some(ref mut b) = st.active_bubble {
        let elapsed = b.started.elapsed().as_millis() as u32;
        if elapsed >= b.total_ms {
            ShowWindow(bubble_hwnd, SW_HIDE);
            st.active_bubble = None;
        } else {
            let fade_in = 85u32;
            let fade_out = 200u32;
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

            if b.last_frame != Some((alpha, y_offset)) {
                let pt_dst = POINT {
                    x: b.base_x,
                    y: b.base_y + y_offset,
                };
                let size = SIZE {
                    cx: b.surface.cw,
                    cy: b.surface.ch,
                };
                let pt_src = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };

                UpdateLayeredWindow(
                    bubble_hwnd,
                    core::ptr::null_mut(),
                    &pt_dst,
                    &size,
                    b.surface.mem_dc,
                    &pt_src,
                    0,
                    &blend,
                    ULW_ALPHA,
                );

                if !b.visible {
                    SetWindowPos(
                        bubble_hwnd,
                        HWND_TOPMOST,
                        pt_dst.x,
                        pt_dst.y,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
                    );
                    b.visible = true;
                }
                b.last_frame = Some((alpha, y_offset));
            }
        }
    }

    if st.active_edge.is_none() && st.active_bubble.is_none() {
        KillTimer(bubble_hwnd, TIMER_ANIM);
        trim_memory();
    }
}

unsafe fn active_monitor_rect() -> Option<RECT> {
    let fg = GetForegroundWindow();
    let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
    if hmon.is_null() {
        return None;
    }
    let mut mi: MONITORINFO = core::mem::zeroed();
    mi.cbSize = core::mem::size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(hmon, &mut mi) != 0 {
        Some(mi.rcMonitor)
    } else {
        None
    }
}

/// Build 4 thin 2px premultiplied edge strips around the active monitor:
/// outer 1px crisp solid color + inner 1px soft translucent feather.
unsafe fn build_active_edge_glow(feedback: FeedbackKind) -> Option<ActiveEdgeGlow> {
    let m = active_monitor_rect()?;
    let w = (m.right - m.left).max(16);
    let h = (m.bottom - m.top).max(16);
    let t = 2i32; // crisp 1px outer line + 1px soft inner feather (2px total!)

    let (r, g, b, total_ms) = match feedback {
        FeedbackKind::LayoutSwitch => (46u8, 213u8, 115u8, 260u32), // Emerald green
        FeedbackKind::Undo => (244u8, 67u8, 54u8, 280u32),          // Crisp coral red
        FeedbackKind::Fix => (242u8, 246u8, 255u8, 200u32),         // Soft luminous white
    };

    let side_h = (h - t * 2).max(1);
    let top = render_edge_strip(w, t, r, g, b, EdgeSide::Top)?;
    let bottom = render_edge_strip(w, t, r, g, b, EdgeSide::Bottom)?;
    let left = render_edge_strip(t, side_h, r, g, b, EdgeSide::Left)?;
    let right = render_edge_strip(t, side_h, r, g, b, EdgeSide::Right)?;

    Some(ActiveEdgeGlow {
        started: Instant::now(),
        total_ms,
        strips: [
            EdgeStrip { x: m.left, y: m.top, surface: top },
            EdgeStrip { x: m.left, y: m.bottom - t, surface: bottom },
            EdgeStrip { x: m.left, y: m.top + t, surface: left },
            EdgeStrip { x: m.right - t, y: m.top + t, surface: right },
        ],
        visible: false,
        last_alpha: None,
    })
}

#[derive(Clone, Copy)]
enum EdgeSide {
    Top,
    Bottom,
    Left,
    Right,
}

unsafe fn render_edge_strip(
    w: i32,
    h: i32,
    r: u8,
    g: u8,
    b: u8,
    side: EdgeSide,
) -> Option<CachedSurface> {
    let mem_dc = CreateCompatibleDC(core::ptr::null_mut());
    if mem_dc.is_null() {
        return None;
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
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
        if !hbm.is_null() {
            DeleteObject(hbm);
        }
        DeleteDC(mem_dc);
        return None;
    }

    let old_bm = SelectObject(mem_dc, hbm);
    let pixels = core::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);

    let premul = |a: u32| -> u32 {
        let pr = (r as u32 * a) / 255;
        let pg = (g as u32 * a) / 255;
        let pb = (b as u32 * a) / 255;
        (a << 24) | (pr << 16) | (pg << 8) | pb
    };
    let outer_px = premul(245); // crisp 1px outer line
    let inner_px = premul(105); // soft 1px inner feather

    for y in 0..h {
        for x in 0..w {
            let is_outer = match side {
                EdgeSide::Top => y == 0,
                EdgeSide::Bottom => y == h - 1,
                EdgeSide::Left => x == 0,
                EdgeSide::Right => x == w - 1,
            };
            pixels[(y * w + x) as usize] = if is_outer { outer_px } else { inner_px };
        }
    }

    Some(CachedSurface {
        mem_dc,
        hbm,
        old_bm,
        cw: w,
        ch: h,
    })
}

unsafe fn build_active_bubble(req: &VisualRequest) -> Option<ActiveBubble> {
    let scale = active_dpi_scale();
    let pw = (req.pill_w as f32 * scale).round() as i32;
    let ph = (req.pill_h as f32 * scale).round() as i32;
    let pad = (SHADOW_PAD as f32 * scale).round() as i32;
    let cw = pw + pad * 2;
    let ch = ph + pad * 2;

    let caret = caret_screen_rect();
    let (anchor_x, anchor_y, raw_x, raw_y) = if let Some(rc) = caret {
        (rc.x, rc.y, rc.x + 3 - pad, rc.y - ph - 4 - pad)
    } else {
        (48, 48, 48, 48)
    };
    let (bx, by) = clamp_to_monitor_anchored(anchor_x, anchor_y, raw_x, raw_y, cw, ch);

    let dark = match req.theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => caret
            .and_then(|rc| sample_is_dark_at(rc.x, rc.y))
            .unwrap_or_else(is_system_dark_mode),
    };

    let surface = render_bubble_surface(&req.label, cw, ch, pad, scale, dark)?;
    Some(ActiveBubble {
        base_x: bx,
        base_y: by,
        scale,
        started: Instant::now(),
        total_ms: req.duration_ms.max(380),
        surface,
        visible: false,
        last_frame: None,
    })
}

fn osd_thread_main(
    pending: Arc<Mutex<Option<VisualRequest>>>,
    hwnd_out: Arc<std::sync::atomic::AtomicUsize>,
) {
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

        let ex_style =
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;

        let hwnd = CreateWindowExW(
            ex_style,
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

        // 4 lightweight hidden strip HWNDs reused for 1–2px screen-edge glow
        let edge_class: Vec<u16> = "LayoEdgeGlowClass\0".encode_utf16().collect();
        let edge_wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(DefWindowProcW),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: core::ptr::null_mut(),
            hCursor: core::ptr::null_mut(),
            hbrBackground: core::ptr::null_mut(),
            lpszMenuName: core::ptr::null(),
            lpszClassName: edge_class.as_ptr(),
        };
        RegisterClassW(&edge_wc);

        let mut edge_hwnds = [core::ptr::null_mut(); 4];
        for slot in &mut edge_hwnds {
            *slot = CreateWindowExW(
                ex_style,
                edge_class.as_ptr(),
                edge_class.as_ptr(),
                WS_POPUP,
                0,
                0,
                2,
                2,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                hinst,
                core::ptr::null(),
            );
        }

        OSD_STATE.with(|c| {
            *c.borrow_mut() = Some(OsdThreadState {
                pending,
                edge_hwnds,
                active_bubble: None,
                active_edge: None,
            });
        });
        hwnd_out.store(hwnd as usize, std::sync::atomic::Ordering::Release);

        // True Win32 message loop: 0% idle CPU, always responsive to WM_SETTINGCHANGE & OS shutdown!
        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&mut msg, core::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        OSD_STATE.with(|c| *c.borrow_mut() = None);
        CoUninitialize();
    }
}

/// Renders the Sonoma-style bubble ONCE into a cached 32-bit premultiplied DIBSection.
unsafe fn render_bubble_surface(
    label: &str,
    cw: i32,
    ch: i32,
    pad: i32,
    scale: f32,
    dark: bool,
) -> Option<CachedSurface> {
    let pw = cw - pad * 2;
    let ph = ch - pad * 2;

    let mem_dc = CreateCompatibleDC(core::ptr::null_mut());
    if mem_dc.is_null() {
        return None;
    }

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
        if !hbm.is_null() {
            DeleteObject(hbm);
        }
        DeleteDC(mem_dc);
        return None;
    }

    let old_bm = SelectObject(mem_dc, hbm);
    let pixels = core::slice::from_raw_parts_mut(bits as *mut u32, (cw * ch) as usize);

    let (bg_r, bg_g, bg_b) = if dark { (32u8, 32u8, 37u8) } else { (252u8, 252u8, 254u8) };
    let (bd_r, bd_g, bd_b) = if dark { (74u8, 74u8, 84u8) } else { (210u8, 210u8, 220u8) };
    let txt_color: u32 = if dark { 0x00F4_F4F7 } else { 0x0018_181B };

    let bg_bgr = ((bg_r as u32) << 16) | ((bg_g as u32) << 8) | (bg_b as u32);
    for p in pixels.iter_mut() {
        *p = bg_bgr;
    }

    let font_name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
    let font_h = -(9.5 * scale).round() as i32;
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
    let wide: Vec<u16> = label.encode_utf16().collect();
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
    SelectObject(mem_dc, old_font);
    if !hfont.is_null() {
        DeleteObject(hfont);
    }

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
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                let a = (cov * 244.0) as u32;
                let (r, g, bl) = if dist > -(1.0 * scale) {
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
                let sfy = (y as f32 + 0.5 - (cy + 1.0 * scale)).abs() - inner_h;
                let sdist = (px.max(0.0).powi(2) + sfy.max(0.0).powi(2)).sqrt()
                    + px.max(sfy).min(0.0)
                    - radius;
                if sdist > 0.0 && sdist < shadow_spread {
                    let t = 1.0 - (sdist / shadow_spread);
                    let max_sa = if dark { 78.0 } else { 44.0 };
                    let sa = (t * t * max_sa) as u32;
                    pixels[idx] = sa << 24;
                } else {
                    pixels[idx] = 0;
                }
            }
        }
    }

    Some(CachedSurface {
        mem_dc,
        hbm,
        old_bm,
        cw,
        ch,
    })
}
