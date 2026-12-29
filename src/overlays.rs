use crate::capture::{capture_region_bgra, window_at_point};
use crate::models::{
    EngineState, LocationMode, PickerResult, RegionRect, SequenceStep, SequenceStepKind,
};
use crate::win_util::{format_hex_color, to_wide_null, virtual_screen_bounds};
use parking_lot::Mutex;
use std::sync::{Arc, OnceLock};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen,
    CreateRoundRectRgn, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint,
    FillRect, FrameRect, InvalidateRect, LineTo, MoveToEx, Rectangle, RoundRect, SelectObject,
    SetBkMode, SetTextColor, SetWindowRgn, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, DT_CENTER, DT_LEFT, DT_NOCLIP, DT_SINGLELINE, DT_VCENTER, FONT_CHARSET,
    FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY, FW_BOLD, FW_SEMIBOLD, PAINTSTRUCT,
    PS_DASH, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN,
    VK_RIGHT, VK_SHIFT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowRect, LoadCursorW,
    RegisterClassW, SetCursor, SetCursorPos, SetForegroundWindow, SetLayeredWindowAttributes,
    SetWindowPos, ShowWindow, CS_DBLCLKS, HWND_TOPMOST, HTCAPTION, HTCLIENT, IDC_CROSS, IDC_HAND,
    LWA_ALPHA, LWA_COLORKEY, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE,
    WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

fn wide_text(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

// ============================================================================
// 1. CROSSHAIR COORDINATE, COLOR & REGION PICKER OVERLAY
// ============================================================================

struct PickerState {
    hwnd: usize,
    purpose: String,
    is_region: bool,
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
    snapshot_bgra: Vec<u8>,
    snap_dc: usize,
    snap_bmp: usize,
    cur_x: i32,
    cur_y: i32,
    dragging: bool,
    drag_start_x: i32,
    drag_start_y: i32,
    on_done: Option<Box<dyn FnOnce(Option<PickerResult>) + Send>>,
}

static PICKER_STATE: OnceLock<Mutex<Option<PickerState>>> = OnceLock::new();
fn picker_slot() -> &'static Mutex<Option<PickerState>> {
    PICKER_STATE.get_or_init(|| Mutex::new(None))
}

static PICKER_CLASS_REG: OnceLock<()> = OnceLock::new();

pub fn open_picker<F>(purpose: String, is_region: bool, on_done: F) -> bool
where
    F: FnOnce(Option<PickerResult>) + Send + 'static,
{
    if picker_slot().lock().is_some() {
        return false;
    }
    let (vx, vy, vw, vh) = virtual_screen_bounds();
    let snapshot = capture_region_bgra(vx, vy, vw, vh);
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }

    let class_name = to_wide_null("PulseClickPickerClass");
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        PICKER_CLASS_REG.get_or_init(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(picker_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(to_wide_null("PulseClick Picker").as_ptr()),
            WS_POPUP,
            vx,
            vy,
            vw,
            vh,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            return false;
        };

        // Pre-upload snapshot once into a cached DIB DC for zero-copy instant BitBlt repaints
        let snap_dc = CreateCompatibleDC(None);
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = vw;
        bi.bmiHeader.biHeight = -vh;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let snap_bmp = CreateDIBSection(Some(snap_dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0)
            .map(|hbm| {
                if !bits.is_null() && !snapshot.is_empty() {
                    std::ptr::copy_nonoverlapping(snapshot.as_ptr(), bits as *mut u8, snapshot.len());
                }
                SelectObject(snap_dc, hbm.into());
                hbm.0 as usize
            })
            .unwrap_or(0);

        *picker_slot().lock() = Some(PickerState {
            hwnd: hwnd.0 as usize,
            purpose,
            is_region,
            vx,
            vy,
            vw,
            vh,
            snapshot_bgra: snapshot,
            snap_dc: snap_dc.0 as usize,
            snap_bmp,
            cur_x: pt.x,
            cur_y: pt.y,
            dragging: false,
            drag_start_x: pt.x,
            drag_start_y: pt.y,
            on_done: Some(Box::new(on_done)),
        });

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetForegroundWindow(hwnd);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    true
}

fn sample_snapshot(st: &PickerState, sx: i32, sy: i32) -> (u8, u8, u8) {
    let lx = (sx - st.vx).clamp(0, st.vw - 1);
    let ly = (sy - st.vy).clamp(0, st.vh - 1);
    let idx = ((ly * st.vw + lx) * 4) as usize;
    if idx + 2 < st.snapshot_bgra.len() {
        (
            st.snapshot_bgra[idx + 2],
            st.snapshot_bgra[idx + 1],
            st.snapshot_bgra[idx],
        )
    } else {
        (0, 0, 0)
    }
}

fn finish_picker(confirm: bool, rx: i32, ry: i32, rw: i32, rh: i32) {
    let taken = picker_slot().lock().take();
    if let Some(mut st) = taken {
        let hwnd = HWND(st.hwnd as *mut _);
        unsafe {
            let _ = ReleaseCapture();
            if !hwnd.0.is_null() {
                let _ = DestroyWindow(hwnd);
            }
            if st.snap_dc != 0 {
                let _ = DeleteDC(windows::Win32::Graphics::Gdi::HDC(st.snap_dc as *mut _));
            }
            if st.snap_bmp != 0 {
                let _ = DeleteObject(windows::Win32::Graphics::Gdi::HGDIOBJ(st.snap_bmp as *mut _));
            }
        }
        let result = if confirm {
            let (r, g, b) = sample_snapshot(&st, rx, ry);
            let win = window_at_point(rx, ry);
            let (rel_x, rel_y, win_hwnd, win_title, proc_name) = match win {
                Some(w) => (rx - w.client_x, ry - w.client_y, w.hwnd, w.title, w.process_name),
                None => (rx, ry, 0, String::new(), String::new()),
            };
            Some(PickerResult {
                purpose: st.purpose.clone(),
                x: rx,
                y: ry,
                width: rw.max(1),
                height: rh.max(1),
                rel_x,
                rel_y,
                color_hex: format_hex_color(r, g, b),
                hwnd: win_hwnd,
                window_title: win_title,
                process_name: proc_name,
            })
        } else {
            None
        };
        if let Some(cb) = st.on_done.take() {
            cb(result);
        }
    }
}

unsafe extern "system" fn picker_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEMOVE => {
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
            }
            if let Some(st) = picker_slot().lock().as_mut() {
                st.cur_x = pt.x;
                st.cur_y = pt.y;
            }
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
            }
            let is_region = picker_slot()
                .lock()
                .as_ref()
                .map(|s| s.is_region)
                .unwrap_or(false);
            if is_region {
                if let Some(st) = picker_slot().lock().as_mut() {
                    st.dragging = true;
                    st.drag_start_x = pt.x;
                    st.drag_start_y = pt.y;
                    st.cur_x = pt.x;
                    st.cur_y = pt.y;
                }
                unsafe {
                    SetCapture(hwnd);
                }
            } else {
                finish_picker(true, pt.x, pt.y, 1, 1);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let info = picker_slot().lock().as_ref().and_then(|st| {
                if st.is_region && st.dragging {
                    let x0 = st.drag_start_x.min(st.cur_x);
                    let y0 = st.drag_start_y.min(st.cur_y);
                    let w = (st.drag_start_x - st.cur_x).abs().max(1);
                    let h = (st.drag_start_y - st.cur_y).abs().max(1);
                    Some((x0, y0, w, h))
                } else {
                    None
                }
            });
            if let Some((x0, y0, w, h)) = info {
                finish_picker(true, x0, y0, w, h);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            finish_picker(false, 0, 0, 1, 1);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 {
                finish_picker(false, 0, 0, 1, 1);
                return LRESULT(0);
            }
            let shift = unsafe { (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 };
            let step = if shift { 10 } else { 1 };
            if vk == VK_RETURN.0 {
                let pt = picker_slot()
                    .lock()
                    .as_ref()
                    .map(|s| (s.cur_x, s.cur_y))
                    .unwrap_or((0, 0));
                finish_picker(true, pt.0, pt.1, 1, 1);
                return LRESULT(0);
            }
            let (dx, dy) = match vk {
                x if x == VK_LEFT.0 => (-step, 0),
                x if x == VK_RIGHT.0 => (step, 0),
                x if x == VK_UP.0 => (0, -step),
                x if x == VK_DOWN.0 => (0, step),
                _ => (0, 0),
            };
            if dx != 0 || dy != 0 {
                let next = picker_slot().lock().as_mut().map(|s| {
                    s.cur_x += dx;
                    s.cur_y += dy;
                    (s.cur_x, s.cur_y)
                });
                if let Some((nx, ny)) = next {
                    unsafe {
                        let _ = SetCursorPos(nx, ny);
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            if let Some(st) = picker_slot().lock().as_ref() {
                // Fast cached BitBlt back-buffer (zero 66MB copy per mouse move!)
                let mem_dc = CreateCompatibleDC(Some(hdc));
                let frame_bm = windows::Win32::Graphics::Gdi::CreateCompatibleBitmap(hdc, st.vw, st.vh);
                let old_bm = SelectObject(mem_dc, frame_bm.into());
                if st.snap_dc != 0 {
                    let _ = BitBlt(
                        mem_dc,
                        0,
                        0,
                        st.vw,
                        st.vh,
                        Some(windows::Win32::Graphics::Gdi::HDC(st.snap_dc as *mut _)),
                        0,
                        0,
                        SRCCOPY,
                    );
                }
                {

                    let lx = st.cur_x - st.vx;
                    let ly = st.cur_y - st.vy;

                    // Subtle crosshair lines
                    let pen_cross = CreatePen(PS_SOLID, 1, rgb(16, 185, 129));
                    let old_pen = SelectObject(mem_dc, pen_cross.into());
                    let _ = MoveToEx(mem_dc, lx, 0, None);
                    let _ = LineTo(mem_dc, lx, st.vh);
                    let _ = MoveToEx(mem_dc, 0, ly, None);
                    let _ = LineTo(mem_dc, st.vw, ly);
                    SelectObject(mem_dc, old_pen);
                    let _ = DeleteObject(pen_cross.into());

                    // Region drag rectangle
                    if st.is_region && st.dragging {
                        let rx0 = st.drag_start_x.min(st.cur_x) - st.vx;
                        let ry0 = st.drag_start_y.min(st.cur_y) - st.vy;
                        let rx1 = st.drag_start_x.max(st.cur_x) - st.vx;
                        let ry1 = st.drag_start_y.max(st.cur_y) - st.vy;
                        let brush_r = CreateSolidBrush(rgb(16, 185, 129));
                        let rrect = RECT {
                            left: rx0,
                            top: ry0,
                            right: rx1,
                            bottom: ry1,
                        };
                        let _ = FrameRect(mem_dc, &rrect, brush_r);
                        let _ = DeleteObject(brush_r.into());
                        let inner = RECT {
                            left: rx0 + 1,
                            top: ry0 + 1,
                            right: rx1 - 1,
                            bottom: ry1 - 1,
                        };
                        let brush_i = CreateSolidBrush(rgb(255, 255, 255));
                        let _ = FrameRect(mem_dc, &inner, brush_i);
                        let _ = DeleteObject(brush_i.into());
                    }

                    // 8x Magnifier Loupe card near cursor
                    let card_w = 216;
                    let card_h = 196;
                    let mut ox = lx + 26;
                    let mut oy = ly + 26;
                    if ox + card_w > st.vw - 12 {
                        ox = lx - card_w - 26;
                    }
                    if oy + card_h > st.vh - 12 {
                        oy = ly - card_h - 26;
                    }
                    ox = ox.max(8);
                    oy = oy.max(8);

                    let bg_brush = CreateSolidBrush(rgb(14, 17, 23));
                    let border_pen = CreatePen(PS_SOLID, 2, rgb(16, 185, 129));
                    let ob = SelectObject(mem_dc, bg_brush.into());
                    let op = SelectObject(mem_dc, border_pen.into());
                    let _ = RoundRect(mem_dc, ox, oy, ox + card_w, oy + card_h, 14, 14);
                    SelectObject(mem_dc, ob);
                    SelectObject(mem_dc, op);
                    let _ = DeleteObject(bg_brush.into());
                    let _ = DeleteObject(border_pen.into());

                    // Zoomed 15x15 pixel sample drawn at 8x -> 120x120
                    let zoom_src = 15;
                    let zoom_dst = 120;
                    let zx = ox + 12;
                    let zy = oy + 12;
                    let sx_src = (lx - zoom_src / 2).clamp(0, (st.vw - zoom_src).max(0));
                    let sy_src = (ly - zoom_src / 2).clamp(0, (st.vh - zoom_src).max(0));
                    let mut sbi = BITMAPINFO::default();
                    sbi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                    sbi.bmiHeader.biWidth = st.vw;
                    sbi.bmiHeader.biHeight = -st.vh;
                    sbi.bmiHeader.biPlanes = 1;
                    sbi.bmiHeader.biBitCount = 32;
                    sbi.bmiHeader.biCompression = BI_RGB.0;
                    let _ = StretchDIBits(
                        mem_dc,
                        zx,
                        zy,
                        zoom_dst,
                        zoom_dst,
                        sx_src,
                        sy_src,
                        zoom_src,
                        zoom_src,
                        Some(st.snapshot_bgra.as_ptr() as *const _),
                        &sbi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                    // Target pixel center box inside loupe
                    let cell = zoom_dst / zoom_src;
                    let cx_box = zx + (zoom_src / 2) * cell;
                    let cy_box = zy + (zoom_src / 2) * cell;
                    let cbrush = CreateSolidBrush(rgb(16, 185, 129));
                    let _ = FrameRect(
                        mem_dc,
                        &RECT {
                            left: cx_box,
                            top: cy_box,
                            right: cx_box + cell,
                            bottom: cy_box + cell,
                        },
                        cbrush,
                    );
                    let _ = DeleteObject(cbrush.into());

                    // Color swatch + coords text
                    let (cr, cg, cb) = sample_snapshot(st, st.cur_x, st.cur_y);
                    let sw_brush = CreateSolidBrush(rgb(cr, cg, cb));
                    let sw_rect = RECT {
                        left: ox + 144,
                        top: oy + 12,
                        right: ox + card_w - 12,
                        bottom: oy + 62,
                    };
                    let _ = FillRect(mem_dc, &sw_rect, sw_brush);
                    let _ = DeleteObject(sw_brush.into());
                    let sw_border = CreateSolidBrush(rgb(255, 255, 255));
                    let _ = FrameRect(mem_dc, &sw_rect, sw_border);
                    let _ = DeleteObject(sw_border.into());

                    let font_name = to_wide_null("Segoe UI");
                    let hfont = CreateFontW(
                        14,
                        0,
                        0,
                        0,
                        FW_SEMIBOLD.0 as i32,
                        0,
                        0,
                        0,
                        FONT_CHARSET(0),
                        FONT_OUTPUT_PRECISION(0),
                        FONT_CLIP_PRECISION(0),
                        FONT_QUALITY(0),
                        0,
                        PCWSTR(font_name.as_ptr()),
                    );
                    let old_font = SelectObject(mem_dc, hfont.into());
                    let _ = SetBkMode(mem_dc, TRANSPARENT);
                    let _ = SetTextColor(mem_dc, rgb(235, 240, 248));

                    let hex_str = format_hex_color(cr, cg, cb);
                    let mut hex_w = wide_text(&hex_str);
                    let _ = DrawTextW(
                        mem_dc,
                        &mut hex_w,
                        &mut RECT {
                            left: ox + 144,
                            top: oy + 68,
                            right: ox + card_w - 10,
                            bottom: oy + 88,
                        },
                        DT_LEFT | DT_SINGLELINE | DT_NOCLIP,
                    );

                    let pos_txt = format!("X: {}\nY: {}", st.cur_x, st.cur_y);
                    let mut pos_w = wide_text(&pos_txt);
                    let _ = DrawTextW(
                        mem_dc,
                        &mut pos_w,
                        &mut RECT {
                            left: ox + 144,
                            top: oy + 92,
                            right: ox + card_w - 10,
                            bottom: oy + 132,
                        },
                        DT_LEFT | DT_NOCLIP,
                    );

                    let hint = if st.is_region {
                        if st.dragging {
                            format!(
                                "Region: {} x {} px  (Release to confirm)",
                                (st.cur_x - st.drag_start_x).abs(),
                                (st.cur_y - st.drag_start_y).abs()
                            )
                        } else {
                            "Drag region  ·  Right-click/Esc cancel".to_string()
                        }
                    } else {
                        "Click pick  ·  Arrows nudge  ·  Esc cancel".to_string()
                    };
                    let _ = SetTextColor(mem_dc, rgb(148, 163, 184));
                    let mut hint_w = wide_text(&hint);
                    let _ = DrawTextW(
                        mem_dc,
                        &mut hint_w,
                        &mut RECT {
                            left: ox + 12,
                            top: oy + 144,
                            right: ox + card_w - 12,
                            bottom: oy + 166,
                        },
                        DT_LEFT | DT_SINGLELINE | DT_NOCLIP,
                    );

                    let mut sub_w = wide_text(&format!("Target: {}", st.purpose));
                    let _ = SetTextColor(mem_dc, rgb(16, 185, 129));
                    let _ = DrawTextW(
                        mem_dc,
                        &mut sub_w,
                        &mut RECT {
                            left: ox + 12,
                            top: oy + 168,
                            right: ox + card_w - 12,
                            bottom: oy + 188,
                        },
                        DT_LEFT | DT_SINGLELINE | DT_NOCLIP,
                    );

                    SelectObject(mem_dc, old_font);
                    let _ = DeleteObject(hfont.into());

                    let _ = BitBlt(hdc, 0, 0, st.vw, st.vh, Some(mem_dc), 0, 0, SRCCOPY);
                    SelectObject(mem_dc, old_bm);
                    let _ = DeleteObject(frame_bm.into());
                }
                let _ = DeleteDC(mem_dc);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        },
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ============================================================================
// 2. CLICK-THROUGH PIN MARKERS OVERLAY
// ============================================================================

struct PinData {
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
    fixed_point: Option<(i32, i32)>,
    region: Option<RegionRect>,
    steps: Vec<(usize, SequenceStep)>,
    pixel_point: Option<(i32, i32, String)>,
}

static PIN_STATE: OnceLock<Mutex<Option<(usize, PinData)>>> = OnceLock::new();
fn pin_slot() -> &'static Mutex<Option<(usize, PinData)>> {
    PIN_STATE.get_or_init(|| Mutex::new(None))
}
static PIN_CLASS_REG: OnceLock<()> = OnceLock::new();

pub fn update_pin_overlay(
    show: bool,
    loc_mode: LocationMode,
    fixed: (i32, i32),
    region: RegionRect,
    steps: &[SequenceStep],
    pixel_point: Option<(i32, i32, String)>,
) {
    if !show {
        let existing = pin_slot().lock().take();
        if let Some((h, _)) = existing {
            unsafe {
                let _ = DestroyWindow(HWND(h as *mut _));
            }
        }
        return;
    }

    let (vx, vy, vw, vh) = virtual_screen_bounds();
    let data = PinData {
        vx,
        vy,
        vw,
        vh,
        fixed_point: if loc_mode == LocationMode::FixedPoint {
            Some(fixed)
        } else {
            None
        },
        region: if loc_mode == LocationMode::RandomRegion {
            Some(region)
        } else {
            None
        },
        steps: steps
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.enabled
                    && !s.use_current_cursor
                    && matches!(
                        s.kind,
                        SequenceStepKind::Click
                            | SequenceStepKind::Move
                            | SequenceStepKind::Drag
                            | SequenceStepKind::Scroll
                            | SequenceStepKind::WaitPixel
                    )
            })
            .map(|(i, s)| (i + 1, s.clone()))
            .collect(),
        pixel_point,
    };

    let mut slot = pin_slot().lock();
    if let Some((h, old_data)) = slot.as_mut() {
        *old_data = data;
        let hwnd = HWND(*h as *mut _);
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, true);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                vx,
                vy,
                vw,
                vh,
                SWP_NOACTIVATE,
            );
        }
        return;
    }

    let class_name = to_wide_null("PulseClickPinsClass");
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        PIN_CLASS_REG.get_or_init(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(pin_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(to_wide_null("PulseClick Pins").as_ptr()),
            WS_POPUP,
            vx,
            vy,
            vw,
            vh,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();

        // Magenta color key = fully transparent click-through background
        let _ = SetLayeredWindowAttributes(hwnd, rgb(255, 0, 255), 220, LWA_COLORKEY | LWA_ALPHA);
        *slot = Some((hwnd.0 as usize, data));
        drop(slot);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

unsafe extern "system" fn pin_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            if let Some((_, d)) = pin_slot().lock().as_ref() {
                let key_brush = CreateSolidBrush(rgb(255, 0, 255));
                let full = RECT {
                    left: 0,
                    top: 0,
                    right: d.vw,
                    bottom: d.vh,
                };
                let _ = FillRect(hdc, &full, key_brush);
                let _ = DeleteObject(key_brush.into());

                let font_w = to_wide_null("Segoe UI");
                let hfont = CreateFontW(
                    13,
                    0,
                    0,
                    0,
                    FW_BOLD.0 as i32,
                    0,
                    0,
                    0,
                    FONT_CHARSET(0),
                    FONT_OUTPUT_PRECISION(0),
                    FONT_CLIP_PRECISION(0),
                    FONT_QUALITY(0),
                    0,
                    PCWSTR(font_w.as_ptr()),
                );
                let old_font = SelectObject(hdc, hfont.into());
                let _ = SetBkMode(hdc, TRANSPARENT);
                let _ = SetTextColor(hdc, rgb(255, 255, 255));

                // Draw region box
                if let Some(ref reg) = d.region {
                    let pen = CreatePen(PS_DASH, 2, rgb(6, 182, 212));
                    let old_p = SelectObject(hdc, pen.into());
                    let null_b = CreateSolidBrush(rgb(255, 0, 255));
                    let old_b = SelectObject(hdc, null_b.into());
                    let _ = Rectangle(
                        hdc,
                        reg.x - d.vx,
                        reg.y - d.vy,
                        reg.x - d.vx + reg.width,
                        reg.y - d.vy + reg.height,
                    );
                    SelectObject(hdc, old_p);
                    SelectObject(hdc, old_b);
                    let _ = DeleteObject(pen.into());
                    let _ = DeleteObject(null_b.into());
                }

                // Draw fixed target pin
                if let Some((fx, fy)) = d.fixed_point {
                    draw_badge(hdc, fx - d.vx, fy - d.vy, "F", rgb(16, 185, 129));
                }

                // Draw pixel trigger marker
                if let Some((px, py, _)) = &d.pixel_point {
                    draw_badge(hdc, px - d.vx, py - d.vy, "P", rgb(245, 158, 11));
                }

                // Connector lines between sequence steps (respect WaitPixel coords too!)
                let step_pin_pos = |s: &SequenceStep| -> (i32, i32) {
                    if s.kind == SequenceStepKind::WaitPixel {
                        (s.pixel_x - d.vx, s.pixel_y - d.vy)
                    } else {
                        (s.x - d.vx, s.y - d.vy)
                    }
                };
                if d.steps.len() >= 2 {
                    let lpen = CreatePen(PS_DASH, 1, rgb(16, 185, 129));
                    let old_p = SelectObject(hdc, lpen.into());
                    for w in d.steps.windows(2) {
                        let (ax, ay) = step_pin_pos(&w[0].1);
                        let (bx, by) = step_pin_pos(&w[1].1);
                        let _ = MoveToEx(hdc, ax, ay, None);
                        let _ = LineTo(hdc, bx, by);
                    }
                    SelectObject(hdc, old_p);
                    let _ = DeleteObject(lpen.into());
                }

                for (num, s) in &d.steps {
                    let (sx, sy) = step_pin_pos(s);
                    let col = match s.kind {
                        SequenceStepKind::Drag => rgb(139, 92, 246),
                        SequenceStepKind::WaitPixel => rgb(245, 158, 11),
                        SequenceStepKind::Scroll => rgb(6, 182, 212),
                        _ => rgb(16, 185, 129),
                    };
                    if s.kind == SequenceStepKind::Drag {
                        let ex = s.end_x - d.vx;
                        let ey = s.end_y - d.vy;
                        let dpen = CreatePen(PS_SOLID, 2, rgb(139, 92, 246));
                        let op = SelectObject(hdc, dpen.into());
                        let _ = MoveToEx(hdc, sx, sy, None);
                        let _ = LineTo(hdc, ex, ey);
                        SelectObject(hdc, op);
                        let _ = DeleteObject(dpen.into());
                        draw_badge(hdc, ex, ey, "D", rgb(109, 40, 217));
                    }
                    draw_badge(hdc, sx, sy, &num.to_string(), col);
                }

                SelectObject(hdc, old_font);
                let _ = DeleteObject(hfont.into());
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        },
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe fn draw_badge(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    x: i32,
    y: i32,
    label: &str,
    color: COLORREF,
) {
    let r = 13;
    let brush = unsafe { CreateSolidBrush(color) };
    let pen = unsafe { CreatePen(PS_SOLID, 2, rgb(255, 255, 255)) };
    let ob = unsafe { SelectObject(hdc, brush.into()) };
    let op = unsafe { SelectObject(hdc, pen.into()) };
    let _ = unsafe { Ellipse(hdc, x - r, y - r, x + r, y + r) };
    unsafe {
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        let _ = DeleteObject(brush.into());
        let _ = DeleteObject(pen.into());
    }
    let mut txt = to_wide_null(label);
    let txt_len = txt.len().saturating_sub(1);
    let _ = unsafe {
        DrawTextW(
            hdc,
            &mut txt[..txt_len],
            &mut RECT {
                left: x - r,
                top: y - r,
                right: x + r,
                bottom: y + r,
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        )
    };
}

// ============================================================================
// 3. FLOATING MINI HUD PILL (ALWAYS-ON-TOP DRAGGABLE)
// ============================================================================

struct HudState {
    hwnd: usize,
    state: EngineState,
    cps: f64,
    clicks: u64,
    status: String,
    on_toggle: Option<Arc<dyn Fn() + Send + Sync>>,
    on_moved: Option<Arc<dyn Fn(i32, i32) + Send + Sync>>,
    on_open: Option<Arc<dyn Fn() + Send + Sync>>,
}

static HUD_STATE: OnceLock<Mutex<Option<HudState>>> = OnceLock::new();
fn hud_slot() -> &'static Mutex<Option<HudState>> {
    HUD_STATE.get_or_init(|| Mutex::new(None))
}
static HUD_CLASS_REG: OnceLock<()> = OnceLock::new();

const HUD_W: i32 = 252;
const HUD_H: i32 = 50;

pub fn show_mini_hud<F, M, O>(show: bool, x: i32, y: i32, on_toggle: F, on_moved: M, on_open: O)
where
    F: Fn() + Send + Sync + 'static,
    M: Fn(i32, i32) + Send + Sync + 'static,
    O: Fn() + Send + Sync + 'static,
{
    let mut slot = hud_slot().lock();
    if !show {
        if let Some(st) = slot.as_ref() {
            unsafe {
                let _ = ShowWindow(HWND(st.hwnd as *mut _), SW_HIDE);
            }
        }
        return;
    }

    if let Some(st) = slot.as_mut() {
        st.on_toggle = Some(Arc::new(on_toggle));
        st.on_moved = Some(Arc::new(on_moved));
        st.on_open = Some(Arc::new(on_open));
        let hwnd = HWND(st.hwnd as *mut _);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        return;
    }

    let class_name = to_wide_null("PulseClickHudClass");
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        HUD_CLASS_REG.get_or_init(|| {
            let wc = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(hud_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(to_wide_null("PulseClick HUD").as_ptr()),
            WS_POPUP,
            x.max(0),
            y.max(0),
            HUD_W,
            HUD_H,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();

        let rgn = CreateRoundRectRgn(0, 0, HUD_W + 1, HUD_H + 1, 22, 22);
        let _ = SetWindowRgn(hwnd, Some(rgn), true);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 240, LWA_ALPHA);

        *slot = Some(HudState {
            hwnd: hwnd.0 as usize,
            state: EngineState::Idle,
            cps: 0.0,
            clicks: 0,
            status: "IDLE".to_string(),
            on_toggle: Some(Arc::new(on_toggle)),
            on_moved: Some(Arc::new(on_moved)),
            on_open: Some(Arc::new(on_open)),
        });
        drop(slot);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

pub fn update_mini_hud(state: EngineState, cps: f64, clicks: u64) {
    let hwnd_opt = {
        let mut slot = hud_slot().lock();
        if let Some(st) = slot.as_mut() {
            st.state = state;
            st.cps = cps;
            st.clicks = clicks;
            st.status = match state {
                EngineState::Idle => "IDLE",
                EngineState::Countdown => "WAIT",
                EngineState::WaitingTrigger => "ARMED",
                EngineState::Running => "ACTIVE",
                EngineState::Paused => "PAUSED",
                EngineState::Recording => "REC",
            }
            .to_string();
            Some(st.hwnd)
        } else {
            None
        }
    };
    if let Some(h) = hwnd_opt {
        unsafe {
            let _ = InvalidateRect(Some(HWND(h as *mut _)), None, false);
        }
    }
}

unsafe extern "system" fn hud_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => {
            let hit = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            if hit.0 == HTCLIENT as isize {
                let mut pt = POINT {
                    x: (lparam.0 & 0xFFFF) as i16 as i32,
                    y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                }
                // Right button zone = clickable toggle; rest of pill drags!
                if pt.x >= HUD_W - 72 {
                    return LRESULT(HTCLIENT as isize);
                }
                return LRESULT(HTCAPTION as isize);
            }
            hit
        }
        WM_SETCURSOR => {
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                if pt.x >= HUD_W - 72 {
                    if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                        SetCursor(Some(cur));
                        return LRESULT(1);
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_EXITSIZEMOVE => {
            let mut rc = RECT::default();
            unsafe {
                let _ = GetWindowRect(hwnd, &mut rc);
            }
            let cb = hud_slot().lock().as_ref().and_then(|s| s.on_moved.clone());
            if let Some(f) = cb {
                f(rc.left, rc.top);
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK | WM_NCLBUTTONDBLCLK => {
            let cb = hud_slot().lock().as_ref().and_then(|s| s.on_open.clone());
            if let Some(f) = cb {
                f();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            if x >= HUD_W - 72 {
                let cb = hud_slot()
                    .lock()
                    .as_ref()
                    .and_then(|s| s.on_toggle.clone());
                if let Some(f) = cb {
                    f();
                }
            }
            LRESULT(0)
        }
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            if let Some(st) = hud_slot().lock().as_ref() {
                let bg = CreateSolidBrush(rgb(13, 17, 24));
                let border = match st.state {
                    EngineState::Running => rgb(16, 185, 129),
                    EngineState::Recording => rgb(239, 68, 68),
                    EngineState::Paused | EngineState::WaitingTrigger | EngineState::Countdown => {
                        rgb(245, 158, 11)
                    }
                    EngineState::Idle => rgb(45, 55, 72),
                };
                let bpen = CreatePen(PS_SOLID, 2, border);
                let ob = SelectObject(hdc, bg.into());
                let op = SelectObject(hdc, bpen.into());
                let _ = RoundRect(hdc, 1, 1, HUD_W - 1, HUD_H - 1, 22, 22);
                SelectObject(hdc, ob);
                SelectObject(hdc, op);
                let _ = DeleteObject(bg.into());
                let _ = DeleteObject(bpen.into());

                // Status dot
                let dot_b = CreateSolidBrush(border);
                let dot_p = CreatePen(PS_SOLID, 1, border);
                let ob2 = SelectObject(hdc, dot_b.into());
                let op2 = SelectObject(hdc, dot_p.into());
                let _ = Ellipse(hdc, 14, 18, 26, 30);
                SelectObject(hdc, ob2);
                SelectObject(hdc, op2);
                let _ = DeleteObject(dot_b.into());
                let _ = DeleteObject(dot_p.into());

                let font_w = to_wide_null("Segoe UI");
                let hfont = CreateFontW(
                    13,
                    0,
                    0,
                    0,
                    FW_BOLD.0 as i32,
                    0,
                    0,
                    0,
                    FONT_CHARSET(0),
                    FONT_OUTPUT_PRECISION(0),
                    FONT_CLIP_PRECISION(0),
                    FONT_QUALITY(0),
                    0,
                    PCWSTR(font_w.as_ptr()),
                );
                let of = SelectObject(hdc, hfont.into());
                let _ = SetBkMode(hdc, TRANSPARENT);
                let _ = SetTextColor(hdc, rgb(241, 245, 249));
                let mut line1 = wide_text(&format!("{} · {:.1} CPS", st.status, st.cps));
                let _ = DrawTextW(
                    hdc,
                    &mut line1,
                    &mut RECT {
                        left: 34,
                        top: 7,
                        right: HUD_W - 76,
                        bottom: 24,
                    },
                    DT_LEFT | DT_SINGLELINE | DT_NOCLIP,
                );
                let _ = SetTextColor(hdc, rgb(148, 163, 184));
                let mut line2 = wide_text(&format!("{} clicks", st.clicks));
                let _ = DrawTextW(
                    hdc,
                    &mut line2,
                    &mut RECT {
                        left: 34,
                        top: 24,
                        right: HUD_W - 76,
                        bottom: 42,
                    },
                    DT_LEFT | DT_SINGLELINE | DT_NOCLIP,
                );

                // Action button pill
                let active = matches!(
                    st.state,
                    EngineState::Running | EngineState::Paused | EngineState::WaitingTrigger | EngineState::Countdown
                );
                let btn_col = if active {
                    rgb(220, 38, 38)
                } else {
                    rgb(16, 185, 129)
                };
                let btn_b = CreateSolidBrush(btn_col);
                let btn_p = CreatePen(PS_SOLID, 1, btn_col);
                let ob3 = SelectObject(hdc, btn_b.into());
                let op3 = SelectObject(hdc, btn_p.into());
                let _ = RoundRect(hdc, HUD_W - 68, 10, HUD_W - 10, HUD_H - 10, 12, 12);
                SelectObject(hdc, ob3);
                SelectObject(hdc, op3);
                let _ = DeleteObject(btn_b.into());
                let _ = DeleteObject(btn_p.into());

                let _ = SetTextColor(hdc, rgb(255, 255, 255));
                let mut btn_txt = wide_text(if active { "STOP" } else { "START" });
                let _ = DrawTextW(
                    hdc,
                    &mut btn_txt,
                    &mut RECT {
                        left: HUD_W - 68,
                        top: 10,
                        right: HUD_W - 10,
                        bottom: HUD_H - 10,
                    },
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );

                SelectObject(hdc, of);
                let _ = DeleteObject(hfont.into());
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        },
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
