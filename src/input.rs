use crate::models::{ClickType, InputBackend, ModifierFlags, MouseButtonKind, MovementStyle};
use crate::win_util::{is_extended_vk, virtual_screen_bounds, vk_to_scan};
use rand::Rng;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, mouse_event, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE,
    KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
    KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
    MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, MOUSE_EVENT_FLAGS, VIRTUAL_KEY, VK_CONTROL,
    VK_LWIN, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, PostMessageW, SetCursorPos, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

const XBUTTON1: u32 = 0x0001;
const XBUTTON2: u32 = 0x0002;
const WHEEL_DELTA: i32 = 120;

const MK_LBUTTON: usize = 0x0001;
const MK_RBUTTON: usize = 0x0002;
const MK_SHIFT: usize = 0x0004;
const MK_CONTROL: usize = 0x0008;
const MK_MBUTTON: usize = 0x0010;
const MK_XBUTTON1: usize = 0x0020;
const MK_XBUTTON2: usize = 0x0040;

static INPUT_BLOCKED_FLAG: AtomicBool = AtomicBool::new(false);

pub fn take_input_blocked_flag() -> bool {
    INPUT_BLOCKED_FLAG.swap(false, Ordering::AcqRel)
}

pub fn get_cursor_pos() -> (i32, i32) {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        (pt.x, pt.y)
    }
}

/// Converts virtual desktop pixel coords to Win32 SendInput normalized [0..65535].
pub fn normalize_virtual_coords(x: i32, y: i32, vx: i32, vy: i32, vw: i32, vh: i32) -> (i32, i32) {
    let w = vw.max(1) as f64;
    let h = vh.max(1) as f64;
    let nx = (((x - vx) as f64 + 0.5) * 65536.0 / w).round().clamp(0.0, 65535.0) as i32;
    let ny = (((y - vy) as f64 + 0.5) * 65536.0 / h).round().clamp(0.0, 65535.0) as i32;
    (nx, ny)
}

pub fn ease_in_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

pub fn cubic_bezier_point(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    t: f64,
) -> (f64, f64) {
    let u = 1.0 - t;
    let tt = t * t;
    let uu = u * u;
    let uuu = uu * u;
    let ttt = tt * t;
    let x = uuu * p0.0 + 3.0 * uu * t * p1.0 + 3.0 * u * tt * p2.0 + ttt * p3.0;
    let y = uuu * p0.1 + 3.0 * uu * t * p1.1 + 3.0 * u * tt * p2.1 + ttt * p3.1;
    (x, y)
}

pub fn move_cursor_instant(x: i32, y: i32, backend: InputBackend) {
    match backend {
        InputBackend::PostMessage => {}
        InputBackend::SendInput => unsafe {
            let (vx, vy, vw, vh) = virtual_screen_bounds();
            let (nx, ny) = normalize_virtual_coords(x, y, vx, vy, vw, vh);
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: nx,
                        dy: ny,
                        mouseData: 0,
                        dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            let sent = SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
            if sent == 0 {
                INPUT_BLOCKED_FLAG.store(true, Ordering::Release);
            }
            // Also guarantee exact pixel landing on mixed-DPI multi-monitor setups
            let _ = SetCursorPos(x, y);
        },
        InputBackend::LegacyEvent => unsafe {
            let _ = SetCursorPos(x, y);
        },
    }
}

pub fn move_cursor_styled(
    target_x: i32,
    target_y: i32,
    style: MovementStyle,
    duration_ms: u32,
    backend: InputBackend,
    stop_flag: &AtomicBool,
) -> bool {
    if backend == InputBackend::PostMessage {
        return true;
    }
    if style == MovementStyle::Instant || duration_ms <= 8 {
        move_cursor_instant(target_x, target_y, backend);
        return true;
    }
    let (sx, sy) = get_cursor_pos();
    let dx = (target_x - sx) as f64;
    let dy = (target_y - sy) as f64;
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < 2.0 {
        move_cursor_instant(target_x, target_y, backend);
        return true;
    }

    let mut rng = rand::thread_rng();
    let perp_x = -dy / dist;
    let perp_y = dx / dist;
    let arc = (dist * rng.gen_range(-0.22..0.22)).clamp(-140.0, 140.0);
    let p0 = (sx as f64, sy as f64);
    let p3 = (target_x as f64, target_y as f64);
    let p1 = (
        sx as f64 + dx * 0.30 + perp_x * arc * rng.gen_range(0.6..1.1),
        sy as f64 + dy * 0.30 + perp_y * arc * rng.gen_range(0.6..1.1),
    );
    let p2 = (
        sx as f64 + dx * 0.72 + perp_x * arc * rng.gen_range(-0.4..0.8),
        sy as f64 + dy * 0.72 + perp_y * arc * rng.gen_range(-0.4..0.8),
    );

    let total = Duration::from_millis(duration_ms as u64);
    let start = Instant::now();
    loop {
        if stop_flag.load(Ordering::Relaxed) {
            return false;
        }
        let elapsed = start.elapsed();
        let raw_t = (elapsed.as_secs_f64() / total.as_secs_f64()).min(1.0);
        let t = ease_in_out_cubic(raw_t);
        let (fx, fy) = match style {
            MovementStyle::Linear => (sx as f64 + dx * t, sy as f64 + dy * t),
            MovementStyle::Bezier => cubic_bezier_point(p0, p1, p2, p3, t),
            MovementStyle::Instant => p3,
        };
        move_cursor_instant(fx.round() as i32, fy.round() as i32, backend);
        if raw_t >= 1.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    move_cursor_instant(target_x, target_y, backend);
    true
}

fn mouse_flags(button: MouseButtonKind, down: bool) -> (MOUSE_EVENT_FLAGS, u32) {
    match (button, down) {
        (MouseButtonKind::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
        (MouseButtonKind::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
        (MouseButtonKind::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
        (MouseButtonKind::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
        (MouseButtonKind::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
        (MouseButtonKind::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
        (MouseButtonKind::X1, true) => (MOUSEEVENTF_XDOWN, XBUTTON1),
        (MouseButtonKind::X1, false) => (MOUSEEVENTF_XUP, XBUTTON1),
        (MouseButtonKind::X2, true) => (MOUSEEVENTF_XDOWN, XBUTTON2),
        (MouseButtonKind::X2, false) => (MOUSEEVENTF_XUP, XBUTTON2),
    }
}

pub fn send_mouse_button(button: MouseButtonKind, down: bool, backend: InputBackend) {
    match backend {
        InputBackend::SendInput => unsafe {
            let (flags, data) = mouse_flags(button, down);
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: data,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            let sent = SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
            if sent == 0 {
                INPUT_BLOCKED_FLAG.store(true, Ordering::Release);
            }
        },
        InputBackend::LegacyEvent => unsafe {
            let (flags, data) = mouse_flags(button, down);
            mouse_event(flags, 0, 0, data as i32, 0);
        },
        InputBackend::PostMessage => {}
    }
}

pub fn post_mouse_move(hwnd: HWND, screen_x: i32, screen_y: i32) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let mut pt = POINT {
            x: screen_x,
            y: screen_y,
        };
        let _ = ScreenToClient(hwnd, &mut pt);
        let lparam = make_lparam(pt.x, pt.y);
        let _ = PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(0), lparam);
    }
}

pub fn post_mouse_button(
    hwnd: HWND,
    button: MouseButtonKind,
    down: bool,
    screen_x: i32,
    screen_y: i32,
    mods: &ModifierFlags,
) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let mut pt = POINT {
            x: screen_x,
            y: screen_y,
        };
        let _ = ScreenToClient(hwnd, &mut pt);
        let lparam = make_lparam(pt.x, pt.y);
        let mut w_mod = 0usize;
        if mods.ctrl {
            w_mod |= MK_CONTROL;
        }
        if mods.shift {
            w_mod |= MK_SHIFT;
        }
        let (msg, wparam) = match (button, down) {
            (MouseButtonKind::Left, true) => (WM_LBUTTONDOWN, w_mod | MK_LBUTTON),
            (MouseButtonKind::Left, false) => (WM_LBUTTONUP, w_mod),
            (MouseButtonKind::Right, true) => (WM_RBUTTONDOWN, w_mod | MK_RBUTTON),
            (MouseButtonKind::Right, false) => (WM_RBUTTONUP, w_mod),
            (MouseButtonKind::Middle, true) => (WM_MBUTTONDOWN, w_mod | MK_MBUTTON),
            (MouseButtonKind::Middle, false) => (WM_MBUTTONUP, w_mod),
            (MouseButtonKind::X1, true) => (WM_XBUTTONDOWN, w_mod | MK_XBUTTON1 | (1 << 16)),
            (MouseButtonKind::X1, false) => (WM_XBUTTONUP, w_mod | (1 << 16)),
            (MouseButtonKind::X2, true) => (WM_XBUTTONDOWN, w_mod | MK_XBUTTON2 | (2 << 16)),
            (MouseButtonKind::X2, false) => (WM_XBUTTONUP, w_mod | (2 << 16)),
        };
        let _ = PostMessageW(Some(hwnd), msg, WPARAM(wparam), lparam);
    }
}

pub fn post_mouse_wheel(hwnd: HWND, delta: i32, horizontal: bool, screen_x: i32, screen_y: i32) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let msg = if horizontal {
            WM_MOUSEHWHEEL
        } else {
            WM_MOUSEWHEEL
        };
        let wparam = ((delta as i16 as u16) as usize) << 16;
        let lparam = make_lparam(screen_x, screen_y);
        let _ = PostMessageW(Some(hwnd), msg, WPARAM(wparam), lparam);
    }
}

fn make_lparam(x: i32, y: i32) -> LPARAM {
    let lo = (x as i16 as u16) as isize;
    let hi = ((y as i16 as u16) as isize) << 16;
    LPARAM(lo | hi)
}

pub fn send_mouse_wheel(delta: i32, horizontal: bool, backend: InputBackend) {
    match backend {
        InputBackend::SendInput => unsafe {
            let flags = if horizontal {
                MOUSEEVENTF_HWHEEL
            } else {
                MOUSEEVENTF_WHEEL
            };
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: delta as u32,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            let _ = SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
        },
        InputBackend::LegacyEvent => unsafe {
            let flags = if horizontal {
                MOUSEEVENTF_HWHEEL
            } else {
                MOUSEEVENTF_WHEEL
            };
            mouse_event(flags, 0, 0, delta, 0);
        },
        InputBackend::PostMessage => {}
    }
}

pub fn send_key_vk(vk: u32, down: bool, backend: InputBackend) {
    let scan = vk_to_scan(vk);
    let extended = is_extended_vk(vk);
    send_key_raw(vk, scan, extended, down, backend);
}

pub fn send_key_raw(vk: u32, scan: u32, extended: bool, down: bool, backend: InputBackend) {
    match backend {
        InputBackend::SendInput | InputBackend::PostMessage => unsafe {
            let mut flags = KEYBD_EVENT_FLAGS(0);
            if scan > 0 {
                flags |= KEYEVENTF_SCANCODE;
            }
            if extended {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            if !down {
                flags |= KEYEVENTF_KEYUP;
            }
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: if scan > 0 {
                            VIRTUAL_KEY(0)
                        } else {
                            VIRTUAL_KEY(vk as u16)
                        },
                        wScan: scan as u16,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            let _ = SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
        },
        InputBackend::LegacyEvent => unsafe {
            let mut flags = KEYBD_EVENT_FLAGS(0);
            if extended {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            if !down {
                flags |= KEYEVENTF_KEYUP;
            }
            keybd_event(vk as u8, scan as u8, flags, 0);
        },
    }
}

pub fn post_key_vk(hwnd: HWND, vk: u32, down: bool) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let scan = vk_to_scan(vk) & 0xFF;
        let mut lparam = 1isize | ((scan as isize) << 16);
        if is_extended_vk(vk) {
            lparam |= 1 << 24;
        }
        let msg = if down {
            WM_KEYDOWN
        } else {
            lparam |= (1 << 30) | (1 << 31);
            WM_KEYUP
        };
        let _ = PostMessageW(Some(hwnd), msg, WPARAM(vk as usize), LPARAM(lparam));
    }
}

pub fn send_modifiers(mods: &ModifierFlags, down: bool, backend: InputBackend) {
    if down {
        if mods.ctrl {
            send_key_vk(VK_CONTROL.0 as u32, true, backend);
        }
        if mods.alt {
            send_key_vk(VK_MENU.0 as u32, true, backend);
        }
        if mods.shift {
            send_key_vk(VK_SHIFT.0 as u32, true, backend);
        }
        if mods.win {
            send_key_vk(VK_LWIN.0 as u32, true, backend);
        }
    } else {
        // Release in reverse order to mirror real OS key chords
        if mods.win {
            send_key_vk(VK_LWIN.0 as u32, false, backend);
        }
        if mods.shift {
            send_key_vk(VK_SHIFT.0 as u32, false, backend);
        }
        if mods.alt {
            send_key_vk(VK_MENU.0 as u32, false, backend);
        }
        if mods.ctrl {
            send_key_vk(VK_CONTROL.0 as u32, false, backend);
        }
    }
}

pub fn has_any_modifier(mods: &ModifierFlags) -> bool {
    mods.ctrl || mods.alt || mods.shift || mods.win
}

pub fn type_unicode_text(text: &str, stop_flag: &AtomicBool, delay_per_char_ms: u64) {
    let mut utf16 = [0u16; 2];
    for ch in text.chars() {
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        let encoded = ch.encode_utf16(&mut utf16);
        unsafe {
            let mut inputs = Vec::with_capacity(encoded.len() * 2);
            for &unit in encoded.iter() {
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0),
                            wScan: unit,
                            dwFlags: KEYEVENTF_UNICODE,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
            for &unit in encoded.iter() {
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0),
                            wScan: unit,
                            dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
        if delay_per_char_ms > 0 {
            std::thread::sleep(Duration::from_millis(delay_per_char_ms));
        }
    }
}

pub fn perform_click_action(
    button: MouseButtonKind,
    click_type: ClickType,
    scroll_notches: i32,
    hold_ms: f64,
    mods: &ModifierFlags,
    backend: InputBackend,
    target_hwnd: HWND,
    screen_x: i32,
    screen_y: i32,
    stop_flag: &AtomicBool,
    high_precision_spin: bool,
) {
    let is_post = backend == InputBackend::PostMessage && !target_hwnd.0.is_null();
    let notches = scroll_notches.max(1);

    match click_type {
        ClickType::ScrollUp => {
            if is_post {
                post_mouse_wheel(target_hwnd, WHEEL_DELTA * notches, false, screen_x, screen_y);
            } else {
                send_mouse_wheel(WHEEL_DELTA * notches, false, backend);
            }
        }
        ClickType::ScrollDown => {
            if is_post {
                post_mouse_wheel(target_hwnd, -WHEEL_DELTA * notches, false, screen_x, screen_y);
            } else {
                send_mouse_wheel(-WHEEL_DELTA * notches, false, backend);
            }
        }
        ClickType::ScrollLeft => {
            if is_post {
                post_mouse_wheel(target_hwnd, -WHEEL_DELTA * notches, true, screen_x, screen_y);
            } else {
                send_mouse_wheel(-WHEEL_DELTA * notches, true, backend);
            }
        }
        ClickType::ScrollRight => {
            if is_post {
                post_mouse_wheel(target_hwnd, WHEEL_DELTA * notches, true, screen_x, screen_y);
            } else {
                send_mouse_wheel(WHEEL_DELTA * notches, true, backend);
            }
        }
        ClickType::Hold => {
            if has_any_modifier(mods) && !is_post {
                send_modifiers(mods, true, backend);
            }
            if is_post {
                post_mouse_button(target_hwnd, button, true, screen_x, screen_y, mods);
            } else {
                send_mouse_button(button, true, backend);
            }
        }
        ClickType::Release => {
            if is_post {
                post_mouse_button(target_hwnd, button, false, screen_x, screen_y, mods);
            } else {
                send_mouse_button(button, false, backend);
            }
            if has_any_modifier(mods) && !is_post {
                send_modifiers(mods, false, backend);
            }
        }
        ClickType::Single | ClickType::Double | ClickType::Triple => {
            let taps = match click_type {
                ClickType::Single => 1,
                ClickType::Double => 2,
                ClickType::Triple => 3,
                _ => 1,
            };
            if has_any_modifier(mods) && !is_post {
                send_modifiers(mods, true, backend);
            }
            for i in 0..taps {
                if stop_flag.load(Ordering::Relaxed) {
                    break;
                }
                if is_post {
                    post_mouse_button(target_hwnd, button, true, screen_x, screen_y, mods);
                } else {
                    send_mouse_button(button, true, backend);
                }
                if hold_ms > 0.05 {
                    precise_sleep_us((hold_ms * 1000.0) as u64, stop_flag, high_precision_spin);
                }
                if is_post {
                    post_mouse_button(target_hwnd, button, false, screen_x, screen_y, mods);
                } else {
                    send_mouse_button(button, false, backend);
                }
                if i + 1 < taps {
                    precise_sleep_us(38_000, stop_flag, high_precision_spin);
                }
            }
            if has_any_modifier(mods) && !is_post {
                send_modifiers(mods, false, backend);
            }
        }
    }
}

pub fn post_mouse_drag(
    hwnd: HWND,
    button: MouseButtonKind,
    sx: i32,
    sy: i32,
    ex: i32,
    ey: i32,
    duration_ms: u32,
    stop_flag: &AtomicBool,
) {
    if hwnd.0.is_null() {
        return;
    }
    let no_mods = ModifierFlags::default();
    post_mouse_move(hwnd, sx, sy);
    post_mouse_button(hwnd, button, true, sx, sy, &no_mods);
    let steps = (duration_ms / 16).max(4);
    for i in 1..=steps {
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        let t = i as f64 / steps as f64;
        let x = (sx as f64 + (ex - sx) as f64 * t).round() as i32;
        let y = (sy as f64 + (ey - sy) as f64 * t).round() as i32;
        post_mouse_move(hwnd, x, y);
        std::thread::sleep(Duration::from_millis(12));
    }
    post_mouse_button(hwnd, button, false, ex, ey, &no_mods);
}

/// Releases all potentially held mouse buttons and modifier keys safely.
pub fn release_all_inputs() {
    for btn in [
        MouseButtonKind::Left,
        MouseButtonKind::Right,
        MouseButtonKind::Middle,
        MouseButtonKind::X1,
        MouseButtonKind::X2,
    ] {
        send_mouse_button(btn, false, InputBackend::SendInput);
    }
    send_key_vk(VK_LWIN.0 as u32, false, InputBackend::SendInput);
    send_key_vk(VK_SHIFT.0 as u32, false, InputBackend::SendInput);
    send_key_vk(VK_MENU.0 as u32, false, InputBackend::SendInput);
    send_key_vk(VK_CONTROL.0 as u32, false, InputBackend::SendInput);
}

pub fn precise_sleep_us(total_us: u64, stop_flag: &AtomicBool, spin_finish: bool) {
    if total_us == 0 {
        return;
    }
    let target = Instant::now() + Duration::from_micros(total_us);
    loop {
        if stop_flag.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        if now >= target {
            return;
        }
        let rem = target.duration_since(now);
        if rem > Duration::from_millis(12) {
            std::thread::sleep(Duration::from_millis(10));
        } else if rem > Duration::from_micros(1800) {
            std::thread::sleep(Duration::from_millis(1));
        } else if spin_finish {
            std::hint::spin_loop();
        } else {
            std::thread::yield_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_coord_normalization_single_and_multi_monitor() {
        // Single 1920x1080 screen
        let (x0, y0) = normalize_virtual_coords(0, 0, 0, 0, 1920, 1080);
        assert!(x0 <= 32 && y0 <= 64);
        let (xm, ym) = normalize_virtual_coords(960, 540, 0, 0, 1920, 1080);
        assert!((xm - 32785).abs() < 40);
        assert!((ym - 32798).abs() < 60);
        // Secondary monitor to the left: virtual x starts at -1920, width 3840
        let (xl, _) = normalize_virtual_coords(-1920, 0, -1920, 0, 3840, 1080);
        assert!(xl <= 20);
        let (xr, _) = normalize_virtual_coords(1919, 1079, -1920, 0, 3840, 1080);
        assert!(xr >= 65500);
    }

    #[test]
    fn bezier_endpoints_match() {
        let p0 = (10.0, 20.0);
        let p1 = (50.0, 100.0);
        let p2 = (120.0, 10.0);
        let p3 = (200.0, 150.0);
        let start = cubic_bezier_point(p0, p1, p2, p3, 0.0);
        let end = cubic_bezier_point(p0, p1, p2, p3, 1.0);
        assert!((start.0 - 10.0).abs() < 1e-9 && (start.1 - 20.0).abs() < 1e-9);
        assert!((end.0 - 200.0).abs() < 1e-9 && (end.1 - 150.0).abs() < 1e-9);
    }

    #[test]
    fn easing_monotonic_bounds() {
        assert_eq!(ease_in_out_cubic(0.0), 0.0);
        assert_eq!(ease_in_out_cubic(1.0), 1.0);
        assert!((ease_in_out_cubic(0.5) - 0.5).abs() < 1e-9);
        assert!(ease_in_out_cubic(0.25) < 0.25);
        assert!(ease_in_out_cubic(0.75) > 0.75);
    }
}
