use crate::models::{
    BindingKind, HotkeyActivation, HotkeyBinding, HotkeyConfig, MacroEvent, MacroEventKind,
    MacroRecordOptions, MouseButtonKind,
};
use crate::win_util::{format_hotkey_display, is_extended_vk, is_modifier_vk, vk_name};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, PostThreadMessageW, SetWindowsHookExW,
    TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, LLMHF_INJECTED, LLKHF_INJECTED,
    MSG, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN,
    WM_XBUTTONUP,
};

#[derive(Debug, Clone)]
pub enum HookAction {
    ToggleStartStop,
    HoldStart,
    HoldStop,
    PauseResume,
    PanicStop,
    ToggleRecord,
    PlayStopMacro,
    PickPosition,
    ToggleHud,
    CapturedHotkey { target: String, binding: HotkeyBinding },
}

pub struct HookShared {
    pub hotkeys: Mutex<HotkeyConfig>,
    pub record_options: Mutex<MacroRecordOptions>,
    pub recording: AtomicBool,
    pub recorded_events: Mutex<Vec<MacroEvent>>,
    pub last_event_instant: Mutex<Option<Instant>>,
    pub last_move_pos: Mutex<(i32, i32)>,
    pub last_move_instant: Mutex<Option<Instant>>,
    pub capture_target: Mutex<Option<String>>,
    pub hold_active: AtomicBool,
    pub last_user_mouse_move_ms: AtomicU64,
    pub last_user_mouse_x: AtomicI32,
    pub last_user_mouse_y: AtomicI32,
    pub callback: Mutex<Option<Box<dyn Fn(HookAction) + Send + Sync>>>,
    pub hook_thread_id: AtomicU32,
    pub suppress_key_down_vk: AtomicU32,
    pub suppress_mouse_btn: AtomicU32,
    pub key_is_down: Mutex<[bool; 256]>,
    pub rec_mouse_down: Mutex<[bool; 6]>,
    pub rec_key_down: Mutex<[bool; 256]>,
}

impl Default for HookShared {
    fn default() -> Self {
        Self {
            hotkeys: Mutex::new(HotkeyConfig::default()),
            record_options: Mutex::new(MacroRecordOptions::default()),
            recording: AtomicBool::new(false),
            recorded_events: Mutex::new(Vec::new()),
            last_event_instant: Mutex::new(None),
            last_move_pos: Mutex::new((0, 0)),
            last_move_instant: Mutex::new(None),
            capture_target: Mutex::new(None),
            hold_active: AtomicBool::new(false),
            last_user_mouse_move_ms: AtomicU64::new(0),
            last_user_mouse_x: AtomicI32::new(0),
            last_user_mouse_y: AtomicI32::new(0),
            callback: Mutex::new(None),
            hook_thread_id: AtomicU32::new(0),
            suppress_key_down_vk: AtomicU32::new(0),
            suppress_mouse_btn: AtomicU32::new(0),
            key_is_down: Mutex::new([false; 256]),
            rec_mouse_down: Mutex::new([false; 6]),
            rec_key_down: Mutex::new([false; 256]),
        }
    }
}

static SHARED: OnceLock<HookShared> = OnceLock::new();

pub fn hook_state() -> &'static HookShared {
    SHARED.get_or_init(HookShared::default)
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn start_hooks<F>(cfg: HotkeyConfig, rec_opts: MacroRecordOptions, on_action: F)
where
    F: Fn(HookAction) + Send + Sync + 'static,
{
    let st = hook_state();
    *st.hotkeys.lock() = cfg;
    *st.record_options.lock() = rec_opts;
    *st.callback.lock() = Some(Box::new(on_action));

    std::thread::Builder::new()
        .name("pulseclick-hooks".to_string())
        .spawn(|| unsafe {
            let tid = windows::Win32::System::Threading::GetCurrentThreadId();
            hook_state().hook_thread_id.store(tid, Ordering::Release);

            let kb_hook: HHOOK =
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), None, 0).unwrap_or_default();
            let ms_hook: HHOOK =
                SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0).unwrap_or_default();

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if !kb_hook.0.is_null() {
                let _ = UnhookWindowsHookEx(kb_hook);
            }
            if !ms_hook.0.is_null() {
                let _ = UnhookWindowsHookEx(ms_hook);
            }
        })
        .ok();
}

pub fn stop_hooks() {
    let tid = hook_state().hook_thread_id.load(Ordering::Acquire);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn update_hotkeys(cfg: HotkeyConfig) {
    *hook_state().hotkeys.lock() = cfg;
}

pub fn update_record_options(opts: MacroRecordOptions) {
    *hook_state().record_options.lock() = opts;
}

pub fn begin_capture_hotkey(target: String) {
    *hook_state().capture_target.lock() = Some(target);
}

pub fn cancel_capture_hotkey() {
    *hook_state().capture_target.lock() = None;
}

pub fn is_recording() -> bool {
    hook_state().recording.load(Ordering::Acquire)
}

pub fn start_recording() {
    let st = hook_state();
    st.recorded_events.lock().clear();
    *st.last_event_instant.lock() = Some(Instant::now());
    *st.last_move_instant.lock() = None;
    *st.rec_mouse_down.lock() = [false; 6];
    *st.rec_key_down.lock() = [false; 256];
    st.recording.store(true, Ordering::Release);
}

pub fn stop_recording() -> Vec<MacroEvent> {
    let st = hook_state();
    st.recording.store(false, Ordering::Release);
    let mut events = st.recorded_events.lock().drain(..).collect::<Vec<_>>();
    // Trim trailing keyup for the hotkey if it snuck in at 0ms
    while let Some(last) = events.last() {
        if last.kind == MacroEventKind::KeyUp && last.delay_ms < 2.0 {
            let hk = st.hotkeys.lock();
            if hk.record_macro.kind == BindingKind::Key && hk.record_macro.code == last.vk {
                events.pop();
                continue;
            }
        }
        break;
    }
    events
}

fn emit(action: HookAction) {
    if let Some(cb) = hook_state().callback.lock().as_ref() {
        cb(action);
    }
}

fn modifiers_pressed() -> (bool, bool, bool) {
    unsafe {
        let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        let alt = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
        let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
        (ctrl, alt, shift)
    }
}

fn matches_binding(b: &HotkeyBinding, kind: BindingKind, code: u32, ctrl: bool, alt: bool, shift: bool) -> bool {
    if b.is_empty() || b.kind != kind || b.code != code {
        return false;
    }
    b.ctrl == ctrl && b.alt == alt && b.shift == shift
}

fn push_macro_event(
    kind: MacroEventKind,
    x: i32,
    y: i32,
    button: Option<MouseButtonKind>,
    delta: i32,
    vk: u32,
    scan: u32,
    extended: bool,
) {
    let st = hook_state();
    let now = Instant::now();
    let delay_ms = {
        let mut last = st.last_event_instant.lock();
        let d = last
            .map(|t| now.duration_since(t).as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        *last = Some(now);
        d
    };
    let ev = MacroEvent {
        id: Uuid::new_v4().to_string(),
        delay_ms: (delay_ms * 100.0).round() / 100.0,
        kind,
        x,
        y,
        button,
        delta,
        vk,
        scan,
        extended,
        key_name: if vk > 0 { vk_name(vk) } else { String::new() },
    };
    let mut events = st.recorded_events.lock();
    if events.len() < 15_000 {
        events.push(ev);
    }
}

pub fn should_record_move(
    prev_x: i32,
    prev_y: i32,
    x: i32,
    y: i32,
    elapsed_ms: u128,
    min_dist_px: u32,
    min_interval_ms: u32,
) -> bool {
    if elapsed_ms < min_interval_ms as u128 {
        return false;
    }
    let dx = (x - prev_x) as f64;
    let dy = (y - prev_y) as f64;
    (dx * dx + dy * dy).sqrt() >= min_dist_px as f64
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let injected = (kb.flags.0 & LLKHF_INJECTED.0) != 0;
        if !injected {
            let msg = wparam.0 as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            let vk = kb.vkCode;
            let vk_idx = (vk as usize).min(255);
            let is_repeat = if is_down {
                let mut down_map = hook_state().key_is_down.lock();
                let was = down_map[vk_idx];
                down_map[vk_idx] = true;
                was
            } else if is_up {
                let mut down_map = hook_state().key_is_down.lock();
                down_map[vk_idx] = false;
                false
            } else {
                false
            };
            let (ctrl, alt, shift) = modifiers_pressed();

            // 1. Hotkey capture mode (only on initial physical press)
            if is_down && !is_repeat && !is_modifier_vk(vk) {
                let cap = hook_state().capture_target.lock().take();
                if let Some(target) = cap {
                    if vk == VK_ESCAPE.0 as u32 && !ctrl && !alt && !shift {
                        emit(HookAction::CapturedHotkey {
                            target,
                            binding: HotkeyBinding {
                                kind: BindingKind::Key,
                                code: 0,
                                ctrl: false,
                                alt: false,
                                shift: false,
                                display: "Unbound".to_string(),
                            },
                        });
                    } else {
                        let mut b = HotkeyBinding {
                            kind: BindingKind::Key,
                            code: vk,
                            ctrl,
                            alt,
                            shift,
                            display: String::new(),
                        };
                        b.display = format_hotkey_display(&b);
                        emit(HookAction::CapturedHotkey { target, binding: b });
                    }
                    hook_state().suppress_key_down_vk.store(vk, Ordering::Release);
                    return LRESULT(1);
                }
            }

            // 2. Always-on built-in panic kill-switch: Ctrl+Shift+Esc
            if is_down && !is_repeat && vk == VK_ESCAPE.0 as u32 && ctrl && shift {
                emit(HookAction::PanicStop);
                return unsafe { CallNextHookEx(None, code, wparam, lparam) };
            }

            // 3. Configured global hotkeys (ignore OS auto-repeat on toggle actions!)
            let hk = hook_state().hotkeys.lock().clone();
            let mut matched_suppress = false;
            let mut is_record_hotkey = false;

            if matches_binding(&hk.record_macro, BindingKind::Key, vk, ctrl, alt, shift) {
                is_record_hotkey = true;
                if is_down && !is_repeat {
                    emit(HookAction::ToggleRecord);
                }
                if is_down {
                    matched_suppress = hk.suppress_hotkey_key;
                }
            } else if matches_binding(&hk.panic_stop, BindingKind::Key, vk, ctrl, alt, shift) {
                if is_down && !is_repeat {
                    emit(HookAction::PanicStop);
                }
                if is_down {
                    matched_suppress = hk.suppress_hotkey_key;
                }
            } else if matches_binding(&hk.pause_resume, BindingKind::Key, vk, ctrl, alt, shift) {
                if is_down && !is_repeat {
                    emit(HookAction::PauseResume);
                }
                if is_down {
                    matched_suppress = hk.suppress_hotkey_key;
                }
            } else if matches_binding(&hk.play_macro, BindingKind::Key, vk, ctrl, alt, shift) {
                if is_down && !is_repeat {
                    emit(HookAction::PlayStopMacro);
                }
                if is_down {
                    matched_suppress = hk.suppress_hotkey_key;
                }
            } else if matches_binding(&hk.pick_position, BindingKind::Key, vk, ctrl, alt, shift) {
                if is_down && !is_repeat {
                    emit(HookAction::PickPosition);
                }
                if is_down {
                    matched_suppress = hk.suppress_hotkey_key;
                }
            } else if matches_binding(&hk.toggle_hud, BindingKind::Key, vk, ctrl, alt, shift) {
                if is_down && !is_repeat {
                    emit(HookAction::ToggleHud);
                }
                if is_down {
                    matched_suppress = hk.suppress_hotkey_key;
                }
            } else if matches_binding(&hk.toggle_start_stop, BindingKind::Key, vk, ctrl, alt, shift) {
                match hk.activation_mode {
                    HotkeyActivation::Toggle => {
                        if is_down && !is_repeat {
                            emit(HookAction::ToggleStartStop);
                        }
                        if is_down {
                            matched_suppress = hk.suppress_hotkey_key;
                        }
                    }
                    HotkeyActivation::Hold => {
                        if is_down && !hook_state().hold_active.swap(true, Ordering::AcqRel) {
                            emit(HookAction::HoldStart);
                        } else if is_up && hook_state().hold_active.swap(false, Ordering::AcqRel) {
                            emit(HookAction::HoldStop);
                        }
                        if is_down {
                            matched_suppress = hk.suppress_hotkey_key;
                        }
                    }
                }
            }

            // Also handle hold release even if modifiers were released early
            if is_up
                && hk.activation_mode == HotkeyActivation::Hold
                && hk.toggle_start_stop.kind == BindingKind::Key
                && hk.toggle_start_stop.code == vk
                && hook_state().hold_active.swap(false, Ordering::AcqRel)
            {
                emit(HookAction::HoldStop);
            }

            // 4. Macro keyboard recording (skip record hotkey & orphan keyups!)
            if hook_state().recording.load(Ordering::Acquire) && !is_record_hotkey {
                let rec_kb = hook_state().record_options.lock().record_keyboard;
                if rec_kb && (is_down || is_up) {
                    let allow = if is_down {
                        hook_state().rec_key_down.lock()[vk_idx] = true;
                        true
                    } else {
                        let mut m = hook_state().rec_key_down.lock();
                        if m[vk_idx] {
                            m[vk_idx] = false;
                            true
                        } else {
                            false
                        }
                    };
                    if allow {
                        let ext = is_extended_vk(vk);
                        push_macro_event(
                            if is_down {
                                MacroEventKind::KeyDown
                            } else {
                                MacroEventKind::KeyUp
                            },
                            0,
                            0,
                            None,
                            0,
                            vk,
                            kb.scanCode,
                            ext,
                        );
                    }
                }
            }

            if matched_suppress {
                hook_state().suppress_key_down_vk.store(vk, Ordering::Release);
                return LRESULT(1);
            }
            if is_up && hook_state().suppress_key_down_vk.load(Ordering::Acquire) == vk {
                hook_state().suppress_key_down_vk.store(0, Ordering::Release);
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let ms = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let injected = (ms.flags & LLMHF_INJECTED) != 0;
        if !injected {
            let msg = wparam.0 as u32;
            let x = ms.pt.x;
            let y = ms.pt.y;
            let st = hook_state();

            if msg == WM_MOUSEMOVE {
                st.last_user_mouse_x.store(x, Ordering::Relaxed);
                st.last_user_mouse_y.store(y, Ordering::Relaxed);
                st.last_user_mouse_move_ms
                    .store(now_unix_ms(), Ordering::Relaxed);

                if st.recording.load(Ordering::Acquire) {
                    let opts = st.record_options.lock().clone();
                    if opts.record_mouse_moves {
                        let (px, py) = *st.last_move_pos.lock();
                        let elapsed = st
                            .last_move_instant
                            .lock()
                            .map(|t| t.elapsed().as_millis())
                            .unwrap_or(9999);
                        if should_record_move(
                            px,
                            py,
                            x,
                            y,
                            elapsed,
                            opts.move_min_distance_px,
                            opts.move_min_interval_ms,
                        ) {
                            *st.last_move_pos.lock() = (x, y);
                            *st.last_move_instant.lock() = Some(Instant::now());
                            push_macro_event(
                                MacroEventKind::MouseMove,
                                x,
                                y,
                                None,
                                0,
                                0,
                                0,
                                false,
                            );
                        }
                    }
                }
            } else {
                let (btn_opt, is_down, wheel_delta) = match msg {
                    WM_LBUTTONDOWN => (Some((MouseButtonKind::Left, 1u32)), true, 0),
                    WM_LBUTTONUP => (Some((MouseButtonKind::Left, 1u32)), false, 0),
                    WM_RBUTTONDOWN => (Some((MouseButtonKind::Right, 2u32)), true, 0),
                    WM_RBUTTONUP => (Some((MouseButtonKind::Right, 2u32)), false, 0),
                    WM_MBUTTONDOWN => (Some((MouseButtonKind::Middle, 3u32)), true, 0),
                    WM_MBUTTONUP => (Some((MouseButtonKind::Middle, 3u32)), false, 0),
                    WM_XBUTTONDOWN => {
                        let hi = ((ms.mouseData >> 16) & 0xFFFF) as u16;
                        if hi == 1 {
                            (Some((MouseButtonKind::X1, 4u32)), true, 0)
                        } else {
                            (Some((MouseButtonKind::X2, 5u32)), true, 0)
                        }
                    }
                    WM_XBUTTONUP => {
                        let hi = ((ms.mouseData >> 16) & 0xFFFF) as u16;
                        if hi == 1 {
                            (Some((MouseButtonKind::X1, 4u32)), false, 0)
                        } else {
                            (Some((MouseButtonKind::X2, 5u32)), false, 0)
                        }
                    }
                    WM_MOUSEWHEEL => {
                        let d = ((ms.mouseData >> 16) as i16) as i32;
                        (None, false, d)
                    }
                    WM_MOUSEHWHEEL => {
                        let d = ((ms.mouseData >> 16) as i16) as i32;
                        (None, false, d)
                    }
                    _ => (None, false, 0),
                };

                // Allow binding middle/X1/X2 mouse buttons as global hotkeys!
                if let Some((btn, btn_code)) = btn_opt {
                    let (ctrl, alt, shift) = modifiers_pressed();
                    if is_down && btn_code >= 3 {
                        let cap = st.capture_target.lock().take();
                        if let Some(target) = cap {
                            let mut b = HotkeyBinding {
                                kind: BindingKind::Mouse,
                                code: btn_code,
                                ctrl,
                                alt,
                                shift,
                                display: String::new(),
                            };
                            b.display = format_hotkey_display(&b);
                            emit(HookAction::CapturedHotkey { target, binding: b });
                            st.suppress_mouse_btn.store(btn_code, Ordering::Release);
                            return LRESULT(1);
                        }
                    }

                    // Swallow matching UP for a suppressed mouse hotkey
                    if !is_down && st.suppress_mouse_btn.load(Ordering::Acquire) == btn_code {
                        st.suppress_mouse_btn.store(0, Ordering::Release);
                        return LRESULT(1);
                    }

                    let hk = st.hotkeys.lock().clone();
                    let mut swallow_mouse = false;
                    let mut is_rec_btn = false;
                    if matches_binding(&hk.toggle_start_stop, BindingKind::Mouse, btn_code, ctrl, alt, shift) {
                        match hk.activation_mode {
                            HotkeyActivation::Toggle => {
                                if is_down {
                                    emit(HookAction::ToggleStartStop);
                                    swallow_mouse = hk.suppress_hotkey_key;
                                }
                            }
                            HotkeyActivation::Hold => {
                                if is_down && !st.hold_active.swap(true, Ordering::AcqRel) {
                                    emit(HookAction::HoldStart);
                                    swallow_mouse = hk.suppress_hotkey_key;
                                } else if !is_down && st.hold_active.swap(false, Ordering::AcqRel) {
                                    emit(HookAction::HoldStop);
                                }
                            }
                        }
                    } else if matches_binding(&hk.pause_resume, BindingKind::Mouse, btn_code, ctrl, alt, shift) && is_down {
                        emit(HookAction::PauseResume);
                        swallow_mouse = hk.suppress_hotkey_key;
                    } else if matches_binding(&hk.panic_stop, BindingKind::Mouse, btn_code, ctrl, alt, shift) && is_down {
                        emit(HookAction::PanicStop);
                        swallow_mouse = hk.suppress_hotkey_key;
                    } else if matches_binding(&hk.record_macro, BindingKind::Mouse, btn_code, ctrl, alt, shift) {
                        is_rec_btn = true;
                        if is_down {
                            emit(HookAction::ToggleRecord);
                            swallow_mouse = hk.suppress_hotkey_key;
                        }
                    } else if matches_binding(&hk.play_macro, BindingKind::Mouse, btn_code, ctrl, alt, shift) && is_down {
                        emit(HookAction::PlayStopMacro);
                        swallow_mouse = hk.suppress_hotkey_key;
                    } else if matches_binding(&hk.pick_position, BindingKind::Mouse, btn_code, ctrl, alt, shift) && is_down {
                        emit(HookAction::PickPosition);
                        swallow_mouse = hk.suppress_hotkey_key;
                    } else if matches_binding(&hk.toggle_hud, BindingKind::Mouse, btn_code, ctrl, alt, shift) && is_down {
                        emit(HookAction::ToggleHud);
                        swallow_mouse = hk.suppress_hotkey_key;
                    }

                    // Handle hold release even if modifiers were released early
                    if !is_down
                        && hk.activation_mode == HotkeyActivation::Hold
                        && hk.toggle_start_stop.kind == BindingKind::Mouse
                        && hk.toggle_start_stop.code == btn_code
                        && st.hold_active.swap(false, Ordering::AcqRel)
                    {
                        emit(HookAction::HoldStop);
                    }

                    if swallow_mouse {
                        st.suppress_mouse_btn.store(btn_code, Ordering::Release);
                        return LRESULT(1);
                    }

                    if st.recording.load(Ordering::Acquire)
                        && !is_rec_btn
                        && st.record_options.lock().record_mouse_clicks
                    {
                        let idx = (btn_code as usize).min(5);
                        let allow = if is_down {
                            st.rec_mouse_down.lock()[idx] = true;
                            true
                        } else {
                            let mut m = st.rec_mouse_down.lock();
                            if m[idx] {
                                m[idx] = false;
                                true
                            } else {
                                false
                            }
                        };
                        if allow {
                            push_macro_event(
                                if is_down {
                                    MacroEventKind::MouseDown
                                } else {
                                    MacroEventKind::MouseUp
                                },
                                x,
                                y,
                                Some(btn),
                                0,
                                0,
                                0,
                                false,
                            );
                        }
                    }
                } else if wheel_delta != 0
                    && st.recording.load(Ordering::Acquire)
                    && st.record_options.lock().record_mouse_wheel
                {
                    let is_h = msg == WM_MOUSEHWHEEL;
                    push_macro_event(
                        MacroEventKind::Wheel,
                        x,
                        y,
                        None,
                        if is_h { wheel_delta } else { wheel_delta },
                        if is_h { 1 } else { 0 },
                        0,
                        is_h,
                    );
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_decimation_filters_tiny_jitter() {
        assert!(!should_record_move(100, 100, 103, 104, 50, 10, 20)); // dist 5 < 10
        assert!(!should_record_move(100, 100, 130, 100, 10, 10, 20)); // elapsed 10 < 20
        assert!(should_record_move(100, 100, 130, 100, 30, 10, 20));
    }
}
