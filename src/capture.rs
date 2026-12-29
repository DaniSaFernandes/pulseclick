use crate::models::WindowInfo;
use crate::win_util::format_hex_color;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    SRCCOPY,
};
use windows::Win32::System::ProcessStatus::K32GetProcessImageFileNameW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetClientRect, GetForegroundWindow, GetWindowLongW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, WindowFromPoint, GA_ROOT, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
};

pub fn read_pixel_rgb(x: i32, y: i32) -> (u8, u8, u8) {
    unsafe {
        let hdc_screen = GetDC(None);
        if hdc_screen.is_invalid() {
            return (0, 0, 0);
        }
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        let hbm = CreateCompatibleBitmap(hdc_screen, 1, 1);
        let old = SelectObject(hdc_mem, hbm.into());
        let _ = BitBlt(hdc_mem, 0, 0, 1, 1, Some(hdc_screen), x, y, SRCCOPY);
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = 1;
        bi.bmiHeader.biHeight = -1;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bgra = [0u8; 4];
        let _ = GetDIBits(
            hdc_mem,
            hbm,
            0,
            1,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbm.into());
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);
        (bgra[2], bgra[1], bgra[0])
    }
}

pub fn capture_region_bgra(x: i32, y: i32, w: i32, h: i32) -> Vec<u8> {
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let mut buf = vec![0u8; (w * h * 4) as usize];
    unsafe {
        let hdc_screen = GetDC(None);
        if hdc_screen.is_invalid() {
            return buf;
        }
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        let hbm = CreateCompatibleBitmap(hdc_screen, w, h);
        let old = SelectObject(hdc_mem, hbm.into());
        let _ = BitBlt(hdc_mem, 0, 0, w, h, Some(hdc_screen), x, y, SRCCOPY);
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h; // top-down
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let _ = GetDIBits(
            hdc_mem,
            hbm,
            0,
            h as u32,
            Some(buf.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbm.into());
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);
    }
    buf
}

pub fn read_pixel_hex(x: i32, y: i32) -> String {
    let (r, g, b) = read_pixel_rgb(x, y);
    format_hex_color(r, g, b)
}

pub fn idle_duration_seconds() -> f64 {
    unsafe {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut info).as_bool() {
            let now = GetTickCount();
            let diff_ms = now.wrapping_sub(info.dwTime);
            diff_ms as f64 / 1000.0
        } else {
            0.0
        }
    }
}

pub fn get_window_title(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return String::new();
    }
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied.max(0) as usize])
    }
}

pub fn get_window_process_name(hwnd: HWND) -> (u32, String) {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return (0, String::new());
        }
        let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (pid, String::new());
        };
        let mut buf = [0u16; 512];
        let len = K32GetProcessImageFileNameW(proc_h, &mut buf);
        let _ = windows::Win32::Foundation::CloseHandle(proc_h);
        if len == 0 {
            return (pid, String::new());
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let name = full.rsplit('\\').next().unwrap_or(&full).to_string();
        (pid, name)
    }
}

pub fn get_window_info(hwnd: HWND) -> Option<WindowInfo> {
    if hwnd.0.is_null() {
        return None;
    }
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        let title = get_window_title(hwnd);
        let (pid, process_name) = get_window_process_name(hwnd);
        let mut rect = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rect);
        let mut crect = RECT::default();
        let _ = GetClientRect(hwnd, &mut crect);
        let mut origin = POINT { x: 0, y: 0 };
        let _ = ClientToScreen(hwnd, &mut origin);
        Some(WindowInfo {
            hwnd: hwnd.0 as usize as u64,
            title,
            process_name,
            pid,
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
            client_x: origin.x,
            client_y: origin.y,
            client_w: crect.right - crect.left,
            client_h: crect.bottom - crect.top,
        })
    }
}

pub fn window_at_point(x: i32, y: i32) -> Option<WindowInfo> {
    unsafe {
        let child = WindowFromPoint(POINT { x, y });
        if child.0.is_null() {
            return None;
        }
        let root = GetAncestor(child, GA_ROOT);
        let target = if root.0.is_null() { child } else { root };
        get_window_info(target)
    }
}

pub fn active_foreground_info() -> (u64, String) {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return (0, String::new());
        }
        (fg.0 as usize as u64, get_window_title(fg))
    }
}

pub fn is_window_alive(hwnd_val: u64) -> bool {
    if hwnd_val == 0 {
        return false;
    }
    unsafe { IsWindow(Some(HWND(hwnd_val as usize as *mut _))).as_bool() }
}

pub fn is_point_inside_hwnd(hwnd_val: u64, x: i32, y: i32) -> bool {
    if hwnd_val == 0 {
        return false;
    }
    unsafe {
        let child = WindowFromPoint(POINT { x, y });
        if child.0.is_null() {
            return false;
        }
        let root = GetAncestor(child, GA_ROOT);
        (root.0 as usize as u64) == hwnd_val || (child.0 as usize as u64) == hwnd_val
    }
}

pub fn client_to_screen_pt(hwnd_val: u64, rx: i32, ry: i32) -> Option<(i32, i32)> {
    if hwnd_val == 0 {
        return None;
    }
    unsafe {
        let hwnd = HWND(hwnd_val as usize as *mut _);
        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        let mut pt = POINT { x: rx, y: ry };
        if ClientToScreen(hwnd, &mut pt).as_bool() {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }
}

struct EnumCtx {
    exclude_hwnd: u64,
    out: Vec<WindowInfo>,
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam.0 as *mut EnumCtx) };
    let val = hwnd.0 as usize as u64;
    if val == ctx.exclude_hwnd {
        return BOOL(1);
    }
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        let title = get_window_title(hwnd);
        if title.trim().is_empty() {
            return BOOL(1);
        }
        if let Some(info) = get_window_info(hwnd) {
            if info.width > 40 && info.height > 40 {
                ctx.out.push(info);
            }
        }
    }
    BOOL(1)
}

pub fn list_visible_windows(exclude_hwnd: u64) -> Vec<WindowInfo> {
    let mut ctx = EnumCtx {
        exclude_hwnd,
        out: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_windows_proc), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    ctx.out
}
