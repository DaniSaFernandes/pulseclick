#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod engine;
mod hooks;
mod input;
mod models;
mod overlays;
mod store;
mod tray;
mod win_util;

use crate::capture::list_visible_windows;
use crate::engine::EngineRuntime;
use crate::hooks::{
    begin_capture_hotkey, cancel_capture_hotkey, start_hooks, start_recording, stop_hooks,
    stop_recording, update_hotkeys, update_record_options, HookAction,
};
use crate::models::{
    AppConfig, AppMode, BindingKind, EngineState, HotkeyBinding, MacroData, MacroEventKind,
    MouseButtonKind, PickerResult, PixelTriggerMode, ProfileData, SequenceStep, SequenceStepKind,
    UiMode,
};
use crate::overlays::{open_picker, show_mini_hud, update_mini_hud, update_pin_overlay};
use crate::store::{set_startup_enabled, Store};
use crate::tray::{destroy_tray, init_tray, set_tray_language, update_tray_state, TrayCommand};
use crate::win_util::{
    detect_system_language, enable_per_monitor_dpi, play_cue, resolve_language, set_dark_titlebar,
    virtual_screen_bounds,
};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::WindowExtWindows;
use tao::window::{Icon, WindowBuilder};
use uuid::Uuid;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
};
use wry::WebViewBuilder;

const INDEX_HTML: &str = include_str!("../ui/index.html");
const STYLES_CSS: &str = include_str!("../ui/styles.css");
const I18N_JS: &str = include_str!("../ui/i18n.js");
const APP_JS: &str = include_str!("../ui/app.js");
const LOGO_64_B64: &str = include_str!("../assets/logo-64.b64");
const APP_ICON_RGBA: &[u8] = include_bytes!("../assets/icon-64.rgba");

fn build_bundled_html() -> String {
    INDEX_HTML
        .replace("<!--__INLINE_CSS__-->", &format!("<style>\n{}\n</style>", STYLES_CSS))
        .replace("<!--__INLINE_JS__-->", &format!("<script>\n{}\n</script>\n<script>\n{}\n</script>", I18N_JS, APP_JS))
        .replace("__LOGO_DATA_URI__", &format!("data:image/png;base64,{}", LOGO_64_B64.trim()))
}

#[derive(Debug)]
enum AppEvent {
    Ipc(String),
    Hook(HookAction),
    Tray(TrayCommand),
    HudToggle,
    HudMoved(i32, i32),
    HudOpen,
    PickerDone(Option<PickerResult>),
    Tick,
}

#[derive(Debug, Deserialize)]
struct IpcMessage {
    cmd: String,
    #[serde(default)]
    payload: Value,
}

struct AppState {
    store: Store,
    config: AppConfig,
    engine: Arc<EngineRuntime>,
    main_hwnd: u64,
    picking_mode: Option<String>,
    restore_after_pick: bool,
    exiting: bool,
}

fn build_app_icon() -> Option<Icon> {
    Icon::from_rgba(APP_ICON_RGBA.to_vec(), 64, 64).ok()
}

fn ensure_single_instance() -> Option<windows::Win32::Foundation::HANDLE> {
    let name = crate::win_util::to_wide_null("Local\\PulseClick_SingleInstance_v1");
    unsafe {
        let Ok(h) = CreateMutexW(None, true, windows::core::PCWSTR(name.as_ptr())) else {
            return None;
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let title = crate::win_util::to_wide_null("PulseClick");
            if let Ok(existing) = FindWindowW(None, windows::core::PCWSTR(title.as_ptr())) {
                if !existing.0.is_null() {
                    let _ = ShowWindow(existing, SW_RESTORE);
                    let _ = ShowWindow(existing, SW_SHOW);
                    let _ = SetForegroundWindow(existing);
                }
            }
            let _ = windows::Win32::Foundation::CloseHandle(h);
            std::process::exit(0);
        }
        Some(h)
    }
}

fn show_hud_helper(
    show: bool,
    x: i32,
    y: i32,
    proxy: &tao::event_loop::EventLoopProxy<AppEvent>,
) {
    let p1 = proxy.clone();
    let p2 = proxy.clone();
    let p3 = proxy.clone();
    show_mini_hud(
        show,
        x,
        y,
        move || {
            let _ = p1.send_event(AppEvent::HudToggle);
        },
        move |nx, ny| {
            let _ = p2.send_event(AppEvent::HudMoved(nx, ny));
        },
        move || {
            let _ = p3.send_event(AppEvent::HudOpen);
        },
    );
}

fn push_event(webview: &wry::WebView, kind: &str, data: &Value) {
    let payload_str = serde_json::to_string(data).unwrap_or_else(|_| "null".to_string());
    let script = format!("window.__pulseReceive && window.__pulseReceive({:?}, {});", kind, payload_str);
    let _ = webview.evaluate_script(&script);
}

fn apply_hotkey_binding(cfg: &mut AppConfig, target: &str, binding: HotkeyBinding) {
    match target {
        "toggle_start_stop" => cfg.hotkeys.toggle_start_stop = binding,
        "pause_resume" => cfg.hotkeys.pause_resume = binding,
        "panic_stop" => cfg.hotkeys.panic_stop = binding,
        "record_macro" => cfg.hotkeys.record_macro = binding,
        "play_macro" => cfg.hotkeys.play_macro = binding,
        "pick_position" => cfg.hotkeys.pick_position = binding,
        "toggle_hud" => cfg.hotkeys.toggle_hud = binding,
        _ => {}
    }
    update_hotkeys(cfg.hotkeys.clone());
}

fn sync_pins(st: &AppState) {
    let px_pt = if st.config.triggers.pixel.mode != PixelTriggerMode::Disabled {
        Some((
            st.config.triggers.pixel.x,
            st.config.triggers.pixel.y,
            st.config.triggers.pixel.target_color_hex.clone(),
        ))
    } else {
        None
    };
    update_pin_overlay(
        st.config.prefs.show_pin_overlay,
        st.config.clicker.location_mode,
        (st.config.clicker.fixed_x, st.config.clicker.fixed_y),
        st.config.clicker.region.clone(),
        &st.config.sequence.steps,
        px_pt,
    );
}

fn send_full_state(webview: &wry::WebView, st: &AppState) {
    let profiles = st.store.list_profiles();
    let macros = st.store.list_macros();
    let windows = list_visible_windows(st.main_hwnd);
    let mut tele = st.engine.build_telemetry(&st.config, true);
    tele.picking_mode = st.picking_mode.clone();
    let data = json!({
        "config": st.config,
        "profiles": profiles,
        "macros": macros,
        "windows": windows,
        "telemetry": tele,
        "detected_language": detect_system_language(),
        "config_path": st.store.config_path().display().to_string(),
    });
    push_event(webview, "full_state", &data);
}

fn toggle_engine(st: &AppState, override_mode: Option<AppMode>) {
    if st.engine.is_running() {
        st.engine.stop(st.config.prefs.sound_cues, "Stopped");
    } else {
        if hooks::hook_state().recording.load(std::sync::atomic::Ordering::Acquire) {
            st.engine.log("warn", "Stop macro recording before starting playback");
            return;
        }
        st.engine.start(st.config.clone(), override_mode);
    }
}

fn toggle_recording(st: &mut AppState, webview: &wry::WebView) {
    if hooks::hook_state().recording.load(std::sync::atomic::Ordering::Acquire) {
        let events = stop_recording();
        let count = events.len();
        st.config.active_macro.events = events;
        st.config.active_macro.created_at = chrono::Utc::now().to_rfc3339();
        let _ = st.store.save_config(&st.config);
        st.engine
            .log("ok", format!("Recorded {} macro events", count));
        if st.config.prefs.sound_cues {
            play_cue("stop");
        }
        push_event(webview, "macro_updated", &json!(st.config.active_macro));
    } else {
        if st.engine.is_running() {
            st.engine.stop(false, "Stopped to start recording");
        }
        update_record_options(st.config.macro_options.clone());
        start_recording();
        st.engine.log("info", "Macro recording started — press record hotkey to stop");
        if st.config.prefs.sound_cues {
            play_cue("record");
        }
    }
}

pub fn convert_macro_to_sequence(m: &MacroData) -> Vec<SequenceStep> {
    let mut steps: Vec<SequenceStep> = Vec::new();
    let mut pending_mouse: Option<(MouseButtonKind, i32, i32, f64)> = None;
    for ev in &m.events {
        match ev.kind {
            MacroEventKind::MouseDown => {
                if ev.delay_ms > 1.0 {
                    if let Some(prev) = steps.last_mut() {
                        prev.delay_after_ms += ev.delay_ms;
                        prev.delay_max_ms = prev.delay_after_ms;
                    }
                }
                pending_mouse = Some((ev.button.unwrap_or(MouseButtonKind::Left), ev.x, ev.y, 0.0));
            }
            MacroEventKind::MouseUp => {
                if let Some((btn, sx, sy, move_ms)) = pending_mouse.take() {
                    let dist = (((ev.x - sx) as f64).powi(2) + ((ev.y - sy) as f64).powi(2)).sqrt();
                    let hold = (move_ms + ev.delay_ms).max(12.0);
                    if dist >= 24.0 {
                        steps.push(SequenceStep {
                            id: Uuid::new_v4().to_string(),
                            label: format!("Drag {:?}", btn),
                            kind: SequenceStepKind::Drag,
                            button: btn,
                            x: sx,
                            y: sy,
                            end_x: ev.x,
                            end_y: ev.y,
                            move_duration_ms: hold.clamp(80.0, 2000.0) as u32,
                            delay_after_ms: 0.0,
                            delay_max_ms: 0.0,
                            ..SequenceStep::default()
                        });
                    } else {
                        steps.push(SequenceStep {
                            id: Uuid::new_v4().to_string(),
                            label: format!("Click {:?}", btn),
                            kind: SequenceStepKind::Click,
                            button: btn,
                            x: sx,
                            y: sy,
                            hold_duration_ms: hold.min(2000.0),
                            delay_after_ms: 0.0,
                            delay_max_ms: 0.0,
                            ..SequenceStep::default()
                        });
                    }
                }
            }
            MacroEventKind::MouseMove => {
                if let Some((_, _, _, ref mut acc)) = pending_mouse {
                    *acc += ev.delay_ms;
                }
            }
            MacroEventKind::KeyDown => {
                if ev.delay_ms > 1.0 {
                    if let Some(prev) = steps.last_mut() {
                        prev.delay_after_ms += ev.delay_ms;
                        prev.delay_max_ms = prev.delay_after_ms;
                    }
                }
                steps.push(SequenceStep {
                    id: Uuid::new_v4().to_string(),
                    label: format!("Key {}", ev.key_name),
                    kind: SequenceStepKind::KeyPress,
                    key_vk: ev.vk,
                    key_name: ev.key_name.clone(),
                    delay_after_ms: 0.0,
                    delay_max_ms: 0.0,
                    ..SequenceStep::default()
                });
            }
            MacroEventKind::Wheel => {
                if ev.delay_ms > 1.0 {
                    if let Some(prev) = steps.last_mut() {
                        prev.delay_after_ms += ev.delay_ms;
                        prev.delay_max_ms = prev.delay_after_ms;
                    }
                }
                let notches = (ev.delta.abs() / 120).max(1);
                let ct = if ev.extended {
                    if ev.delta >= 0 {
                        crate::models::ClickType::ScrollRight
                    } else {
                        crate::models::ClickType::ScrollLeft
                    }
                } else if ev.delta >= 0 {
                    crate::models::ClickType::ScrollUp
                } else {
                    crate::models::ClickType::ScrollDown
                };
                steps.push(SequenceStep {
                    id: Uuid::new_v4().to_string(),
                    label: "Scroll".to_string(),
                    kind: SequenceStepKind::Scroll,
                    click_type: ct,
                    x: ev.x,
                    y: ev.y,
                    scroll_notches: notches,
                    delay_after_ms: 0.0,
                    delay_max_ms: 0.0,
                    ..SequenceStep::default()
                });
            }
            MacroEventKind::KeyUp => {}
        }
    }
    if let Some((btn, sx, sy, _)) = pending_mouse {
        steps.push(SequenceStep {
            id: Uuid::new_v4().to_string(),
            label: format!("Click {:?}", btn),
            kind: SequenceStepKind::Click,
            button: btn,
            x: sx,
            y: sy,
            delay_after_ms: 0.0,
            delay_max_ms: 0.0,
            ..SequenceStep::default()
        });
    }
    steps
}

fn start_picker_flow(
    st: &mut AppState,
    window: &tao::window::Window,
    proxy: &tao::event_loop::EventLoopProxy<AppEvent>,
    purpose: String,
    is_region: bool,
) {
    if st.picking_mode.is_some() {
        return;
    }
    let was_visible = window.is_visible();
    st.restore_after_pick = was_visible;
    st.picking_mode = Some(purpose.clone());
    update_pin_overlay(
        false,
        st.config.clicker.location_mode,
        (0, 0),
        Default::default(),
        &[],
        None,
    );
    if was_visible {
        window.set_visible(false);
        std::thread::sleep(Duration::from_millis(90));
    }
    let p = proxy.clone();
    let opened = open_picker(purpose, is_region, move |res| {
        let _ = p.send_event(AppEvent::PickerDone(res));
    });
    if !opened {
        st.picking_mode = None;
        if was_visible {
            bring_window_to_front(window);
        }
        sync_pins(st);
    }
}

const SIMPLE_W: f64 = 440.0;
const SIMPLE_H: f64 = 596.0;
const SIMPLE_MIN_W: f64 = 396.0;
const SIMPLE_MIN_H: f64 = 530.0;
const SIMPLE_MAX_W: f64 = 560.0;
const SIMPLE_MAX_H: f64 = 760.0;
const ADV_MIN_W: f64 = 960.0;
const ADV_MIN_H: f64 = 640.0;

pub fn clamp_window_origin(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
) -> (i32, i32) {
    let max_x = vx + (vw - w).max(0);
    let max_y = vy + (vh - h).max(0);
    (x.clamp(vx, max_x), y.clamp(vy, max_y))
}

fn apply_window_ui_mode(window: &tao::window::Window, mode: UiMode, adv_w: u32, adv_h: u32) {
    if window.is_maximized() {
        window.set_maximized(false);
    }
    match mode {
        UiMode::Simple => {
            window.set_min_inner_size(Some(LogicalSize::new(SIMPLE_MIN_W, SIMPLE_MIN_H)));
            window.set_max_inner_size(Some(LogicalSize::new(SIMPLE_MAX_W, SIMPLE_MAX_H)));
            window.set_inner_size(LogicalSize::new(SIMPLE_W, SIMPLE_H));
        }
        UiMode::Advanced => {
            let w = (adv_w as f64).max(ADV_MIN_W);
            let h = (adv_h as f64).max(ADV_MIN_H);
            window.set_max_inner_size::<LogicalSize<f64>>(None);
            window.set_min_inner_size(Some(LogicalSize::new(ADV_MIN_W, ADV_MIN_H)));
            window.set_inner_size(LogicalSize::new(w, h));
            if let Ok(pos) = window.outer_position() {
                let os = window.outer_size();
                let (vx, vy, vw, vh) = virtual_screen_bounds();
                let (cx, cy) = clamp_window_origin(
                    pos.x,
                    pos.y,
                    os.width as i32,
                    os.height as i32,
                    vx,
                    vy,
                    vw,
                    vh,
                );
                if cx != pos.x || cy != pos.y {
                    window.set_outer_position(PhysicalPosition::new(cx, cy));
                }
            }
        }
    }
}

fn bring_window_to_front(window: &tao::window::Window) {
    window.set_visible(true);
    window.set_minimized(false);
    unsafe {
        let hwnd = HWND(window.hwnd() as *mut _);
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn main() {
    enable_per_monitor_dpi();
    let _single_instance = ensure_single_instance();

    let args: Vec<String> = std::env::args().collect();
    let launch_minimized = args.iter().any(|a| a == "--minimized");

    let store = Store::new();
    let config = store.load_config();
    let engine = EngineRuntime::new(config.stats.clone());

    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let mut wb = WindowBuilder::new()
        .with_title("PulseClick")
        .with_window_icon(build_app_icon())
        .with_always_on_top(config.prefs.always_on_top)
        .with_visible(!(launch_minimized || config.prefs.start_minimized));
    wb = match config.prefs.ui_mode {
        UiMode::Simple => wb
            .with_inner_size(LogicalSize::new(SIMPLE_W, SIMPLE_H))
            .with_min_inner_size(LogicalSize::new(SIMPLE_MIN_W, SIMPLE_MIN_H))
            .with_max_inner_size(LogicalSize::new(SIMPLE_MAX_W, SIMPLE_MAX_H)),
        UiMode::Advanced => {
            let w = (config.prefs.adv_width as f64).max(ADV_MIN_W);
            let h = (config.prefs.adv_height as f64).max(ADV_MIN_H);
            wb.with_inner_size(LogicalSize::new(w, h))
                .with_min_inner_size(LogicalSize::new(ADV_MIN_W, ADV_MIN_H))
        }
    };
    let window = wb
        .build(&event_loop)
        .expect("Failed to create PulseClick window");

    let main_hwnd_raw = window.hwnd() as u64;
    set_dark_titlebar(HWND(main_hwnd_raw as *mut _), true);
    engine.set_self_hwnd(main_hwnd_raw);

    let ipc_proxy = proxy.clone();
    let bundled_html = build_bundled_html();
    let webview = WebViewBuilder::new()
        .with_html(bundled_html)
        .with_ipc_handler(move |req| {
            let _ = ipc_proxy.send_event(AppEvent::Ipc(req.body().to_string()));
        })
        .build(&window)
        .expect("Failed to initialize WebView2");

    // Start global hooks
    let hook_proxy = proxy.clone();
    start_hooks(
        config.hotkeys.clone(),
        config.macro_options.clone(),
        move |action| {
            let _ = hook_proxy.send_event(AppEvent::Hook(action));
        },
    );

    // Init system tray
    let tray_proxy = proxy.clone();
    init_tray(
        store.list_profiles(),
        config.active_profile_id.clone(),
        resolve_language(&config.prefs.language),
        move |cmd| {
            let _ = tray_proxy.send_event(AppEvent::Tray(cmd));
        },
    );

    let app_state = Arc::new(Mutex::new(AppState {
        store,
        config,
        engine,
        main_hwnd: main_hwnd_raw,
        picking_mode: None,
        restore_after_pick: true,
        exiting: false,
    }));

    // Initial HUD & pin overlays if saved enabled
    {
        let st = app_state.lock();
        if st.config.prefs.show_mini_hud {
            show_hud_helper(true, st.config.prefs.hud_x, st.config.prefs.hud_y, &proxy);
        }
        sync_pins(&st);
    }

    // Telemetry ticker thread (10 Hz)
    let tick_proxy = proxy.clone();
    std::thread::Builder::new()
        .name("pulseclick-tick".to_string())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_millis(100));
            if tick_proxy.send_event(AppEvent::Tick).is_err() {
                break;
            }
        })
        .ok();

    let state_for_loop = Arc::clone(&app_state);
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent { event: win_ev, .. } => match win_ev {
                WindowEvent::Resized(size) => {
                    let mut st = state_for_loop.lock();
                    if st.config.prefs.ui_mode == UiMode::Advanced
                        && window.is_visible()
                        && !window.is_maximized()
                    {
                        let scale = window.scale_factor();
                        let lw = (size.width as f64 / scale).round();
                        let lh = (size.height as f64 / scale).round();
                        if lw >= ADV_MIN_W && lh >= ADV_MIN_H {
                            st.config.prefs.adv_width = lw as u32;
                            st.config.prefs.adv_height = lh as u32;
                        }
                    }
                }
                WindowEvent::CloseRequested => {
                    let st = state_for_loop.lock();
                    if st.config.prefs.minimize_to_tray_on_close && !st.exiting {
                        window.set_visible(false);
                    } else {
                        st.engine.panic_stop(false);
                        let _ = st.store.save_config(&st.config);
                        drop(st);
                        stop_hooks();
                        destroy_tray();
                        *control_flow = ControlFlow::Exit;
                    }
                }
                _ => {}
            },
            Event::UserEvent(app_ev) => match app_ev {
                AppEvent::Tick => {
                    let mut st = state_for_loop.lock();
                    if let Some(dirty_stats) = st.engine.take_dirty_stats() {
                        st.config.stats = dirty_stats;
                        let _ = st.store.save_config(&st.config);
                    }
                    let visible = window.is_visible();
                    let mut tele = st.engine.build_telemetry(&st.config, visible);
                    tele.picking_mode = st.picking_mode.clone();
                    update_mini_hud(tele.state, tele.live_cps, tele.session_clicks);
                    update_tray_state(
                        tele.state,
                        tele.live_cps,
                        tele.session_clicks,
                        st.config.prefs.show_mini_hud,
                        st.config.prefs.show_pin_overlay,
                        None,
                        None,
                    );
                    if visible {
                        push_event(&webview, "telemetry", &json!(tele));
                    }
                }
                AppEvent::HudToggle => {
                    let st = state_for_loop.lock();
                    toggle_engine(&st, None);
                }
                AppEvent::HudMoved(nx, ny) => {
                    let mut st = state_for_loop.lock();
                    st.config.prefs.hud_x = nx.max(0);
                    st.config.prefs.hud_y = ny.max(0);
                    let _ = st.store.save_config(&st.config);
                }
                AppEvent::HudOpen => {
                    bring_window_to_front(&window);
                }
                AppEvent::PickerDone(result) => {
                    let mut st = state_for_loop.lock();
                    st.picking_mode = None;
                    if st.restore_after_pick {
                        bring_window_to_front(&window);
                    }
                    if let Some(res) = result {
                        if st.config.prefs.sound_cues {
                            play_cue("pick");
                        }
                        st.engine.log(
                            "ok",
                            format!("Picked {} at ({}, {}) {}", res.purpose, res.x, res.y, res.color_hex),
                        );
                        push_event(&webview, "picker_result", &json!(res));
                    }
                    sync_pins(&st);
                }
                AppEvent::Tray(cmd) => match cmd {
                    TrayCommand::Show => {
                        bring_window_to_front(&window);
                    }
                    TrayCommand::ToggleStartStop => {
                        let st = state_for_loop.lock();
                        toggle_engine(&st, None);
                    }
                    TrayCommand::TogglePause => {
                        let st = state_for_loop.lock();
                        st.engine.toggle_pause(st.config.prefs.sound_cues);
                    }
                    TrayCommand::PanicStop => {
                        let st = state_for_loop.lock();
                        st.engine.panic_stop(st.config.prefs.sound_cues);
                    }
                    TrayCommand::ToggleHud => {
                        let mut st = state_for_loop.lock();
                        st.config.prefs.show_mini_hud = !st.config.prefs.show_mini_hud;
                        show_hud_helper(
                            st.config.prefs.show_mini_hud,
                            st.config.prefs.hud_x,
                            st.config.prefs.hud_y,
                            &proxy,
                        );
                        let _ = st.store.save_config(&st.config);
                        push_event(&webview, "config_updated", &json!(st.config));
                    }
                    TrayCommand::TogglePins => {
                        let mut st = state_for_loop.lock();
                        st.config.prefs.show_pin_overlay = !st.config.prefs.show_pin_overlay;
                        sync_pins(&st);
                        let _ = st.store.save_config(&st.config);
                        push_event(&webview, "config_updated", &json!(st.config));
                    }
                    TrayCommand::SwitchProfile(id) => {
                        let mut st = state_for_loop.lock();
                        let profiles = st.store.list_profiles();
                        if let Some(prof) = profiles.iter().find(|p| p.id == id) {
                            st.config.active_profile_id = prof.id.clone();
                            st.config.mode = prof.mode;
                            st.config.clicker = prof.clicker.clone();
                            st.config.sequence = prof.sequence.clone();
                            st.config.triggers = prof.triggers.clone();
                            if prof.mode != AppMode::Clicker && st.config.prefs.ui_mode == UiMode::Simple {
                                st.config.prefs.ui_mode = UiMode::Advanced;
                                let (aw, ah) = (st.config.prefs.adv_width, st.config.prefs.adv_height);
                                apply_window_ui_mode(&window, UiMode::Advanced, aw, ah);
                            }
                            let _ = st.store.save_config(&st.config);
                            sync_pins(&st);
                            update_tray_state(
                                st.engine.get_state(),
                                0.0,
                                0,
                                st.config.prefs.show_mini_hud,
                                st.config.prefs.show_pin_overlay,
                                Some(profiles.clone()),
                                Some(st.config.active_profile_id.clone()),
                            );
                            st.engine.log("ok", format!("Switched to profile '{}'", prof.name));
                            send_full_state(&webview, &st);
                        }
                    }
                    TrayCommand::Exit => {
                        let mut st = state_for_loop.lock();
                        st.exiting = true;
                        st.engine.panic_stop(false);
                        let _ = st.store.save_config(&st.config);
                        drop(st);
                        stop_hooks();
                        destroy_tray();
                        *control_flow = ControlFlow::Exit;
                    }
                },
                AppEvent::Hook(action) => match action {
                    HookAction::ToggleStartStop => {
                        let st = state_for_loop.lock();
                        toggle_engine(&st, None);
                    }
                    HookAction::HoldStart => {
                        let st = state_for_loop.lock();
                        if !st.engine.is_running() {
                            st.engine.start(st.config.clone(), None);
                        }
                    }
                    HookAction::HoldStop => {
                        let st = state_for_loop.lock();
                        st.engine.stop(st.config.prefs.sound_cues, "Released trigger");
                    }
                    HookAction::PauseResume => {
                        let st = state_for_loop.lock();
                        st.engine.toggle_pause(st.config.prefs.sound_cues);
                    }
                    HookAction::PanicStop => {
                        let st = state_for_loop.lock();
                        if hooks::is_recording() {
                            let _ = stop_recording();
                            st.engine.log("warn", "Macro recording cancelled by panic stop");
                            push_event(&webview, "toast", &json!({ "level": "error", "message": "Macro recording cancelled" }));
                        }
                        st.engine.panic_stop(st.config.prefs.sound_cues);
                    }
                    HookAction::ToggleRecord => {
                        let mut st = state_for_loop.lock();
                        toggle_recording(&mut st, &webview);
                    }
                    HookAction::PlayStopMacro => {
                        let st = state_for_loop.lock();
                        toggle_engine(&st, Some(AppMode::Macro));
                    }
                    HookAction::PickPosition => {
                        let mut st = state_for_loop.lock();
                        start_picker_flow(&mut st, &window, &proxy, "fixed_point".to_string(), false);
                    }
                    HookAction::ToggleHud => {
                        let mut st = state_for_loop.lock();
                        st.config.prefs.show_mini_hud = !st.config.prefs.show_mini_hud;
                        show_hud_helper(
                            st.config.prefs.show_mini_hud,
                            st.config.prefs.hud_x,
                            st.config.prefs.hud_y,
                            &proxy,
                        );
                        let _ = st.store.save_config(&st.config);
                        push_event(&webview, "config_updated", &json!(st.config));
                    }
                    HookAction::CapturedHotkey { target, binding } => {
                        let mut st = state_for_loop.lock();
                        apply_hotkey_binding(&mut st.config, &target, binding.clone());
                        let _ = st.store.save_config(&st.config);
                        st.engine.log("ok", format!("Hotkey '{}' bound to {}", target, binding.display));
                        push_event(
                            &webview,
                            "hotkey_captured",
                            &json!({ "target": target, "binding": binding, "hotkeys": st.config.hotkeys }),
                        );
                    }
                },
                AppEvent::Ipc(raw) => {
                    let Ok(msg) = serde_json::from_str::<IpcMessage>(&raw) else {
                        return;
                    };
                    match msg.cmd.as_str() {
                        "init" => {
                            let st = state_for_loop.lock();
                            send_full_state(&webview, &st);
                        }
                        "set_ui_mode" => {
                            let mode_opt = msg
                                .payload
                                .get("mode")
                                .and_then(|v| serde_json::from_value::<UiMode>(v.clone()).ok());
                            if let Some(next_mode) = mode_opt {
                                cancel_capture_hotkey();
                                let mut st = state_for_loop.lock();
                                let prev_mode = st.config.prefs.ui_mode;
                                st.config.prefs.ui_mode = next_mode;
                                if next_mode == UiMode::Simple {
                                    st.config.mode = AppMode::Clicker;
                                }
                                let (aw, ah) = (st.config.prefs.adv_width, st.config.prefs.adv_height);
                                if prev_mode != next_mode {
                                    apply_window_ui_mode(&window, next_mode, aw, ah);
                                }
                                let _ = st.store.save_config(&st.config);
                                push_event(&webview, "config_updated", &json!(st.config));
                            }
                        }
                        "save_config" => {
                            if let Ok(mut next_cfg) = serde_json::from_value::<AppConfig>(msg.payload) {
                                let mut st = state_for_loop.lock();
                                let prev_startup = st.config.prefs.launch_at_startup;
                                let prev_hud = st.config.prefs.show_mini_hud;
                                let prev_aot = st.config.prefs.always_on_top;
                                let prev_ui_mode = st.config.prefs.ui_mode;
                                // Preserve live stats, dragged HUD coords, and resized Advanced dimensions managed by Rust
                                next_cfg.stats = st.config.stats.clone();
                                next_cfg.prefs.hud_x = st.config.prefs.hud_x;
                                next_cfg.prefs.hud_y = st.config.prefs.hud_y;
                                next_cfg.prefs.adv_width = st.config.prefs.adv_width;
                                next_cfg.prefs.adv_height = st.config.prefs.adv_height;
                                if next_cfg.prefs.ui_mode == UiMode::Simple {
                                    next_cfg.mode = AppMode::Clicker;
                                }
                                st.config = next_cfg;
                                update_hotkeys(st.config.hotkeys.clone());
                                update_record_options(st.config.macro_options.clone());
                                set_tray_language(&resolve_language(&st.config.prefs.language));
                                if st.config.prefs.ui_mode != prev_ui_mode {
                                    cancel_capture_hotkey();
                                    let (aw, ah) = (st.config.prefs.adv_width, st.config.prefs.adv_height);
                                    apply_window_ui_mode(&window, st.config.prefs.ui_mode, aw, ah);
                                }
                                if st.config.prefs.always_on_top != prev_aot {
                                    window.set_always_on_top(st.config.prefs.always_on_top);
                                }
                                if st.config.prefs.show_mini_hud != prev_hud {
                                    show_hud_helper(
                                        st.config.prefs.show_mini_hud,
                                        st.config.prefs.hud_x,
                                        st.config.prefs.hud_y,
                                        &proxy,
                                    );
                                }
                                if st.config.prefs.launch_at_startup != prev_startup {
                                    if let Err(e) = set_startup_enabled(st.config.prefs.launch_at_startup) {
                                        st.engine.log("warn", e);
                                    }
                                }
                                sync_pins(&st);
                                let _ = st.store.save_config(&st.config);
                            }
                        }
                        "start" => {
                            let mode_override = msg
                                .payload
                                .get("mode")
                                .and_then(|v| serde_json::from_value::<AppMode>(v.clone()).ok());
                            let st = state_for_loop.lock();
                            if !st.engine.is_running() {
                                st.engine.start(st.config.clone(), mode_override);
                            }
                        }
                        "stop" => {
                            let st = state_for_loop.lock();
                            st.engine.stop(st.config.prefs.sound_cues, "Stopped from UI");
                        }
                        "toggle_start_stop" => {
                            let st = state_for_loop.lock();
                            toggle_engine(&st, None);
                        }
                        "pause_resume" => {
                            let st = state_for_loop.lock();
                            st.engine.toggle_pause(st.config.prefs.sound_cues);
                        }
                        "panic_stop" => {
                            let st = state_for_loop.lock();
                            st.engine.panic_stop(st.config.prefs.sound_cues);
                        }
                        "toggle_record" => {
                            let mut st = state_for_loop.lock();
                            toggle_recording(&mut st, &webview);
                        }
                        "save_macro" => {
                            if let Ok(mut mac) = serde_json::from_value::<MacroData>(msg.payload) {
                                let mut st = state_for_loop.lock();
                                if mac.id.is_empty() {
                                    mac.id = Uuid::new_v4().to_string();
                                }
                                if let Err(e) = st.store.save_macro(&mac) {
                                    st.engine.log("error", format!("Save macro failed: {}", e));
                                } else {
                                    st.config.active_macro = mac.clone();
                                    let _ = st.store.save_config(&st.config);
                                    st.engine.log("ok", format!("Saved macro '{}'", mac.name));
                                    push_event(&webview, "macros_list", &json!(st.store.list_macros()));
                                }
                            }
                        }
                        "delete_macro" => {
                            if let Some(id) = msg.payload.get("id").and_then(|v| v.as_str()) {
                                let st = state_for_loop.lock();
                                let _ = st.store.delete_macro(id);
                                push_event(&webview, "macros_list", &json!(st.store.list_macros()));
                            }
                        }
                        "load_macro" => {
                            if let Some(id) = msg.payload.get("id").and_then(|v| v.as_str()) {
                                let mut st = state_for_loop.lock();
                                if let Some(m) = st.store.list_macros().into_iter().find(|x| x.id == id) {
                                    st.config.active_macro = m.clone();
                                    let _ = st.store.save_config(&st.config);
                                    push_event(&webview, "macro_updated", &json!(m));
                                    st.engine.log("info", format!("Loaded macro '{}'", m.name));
                                }
                            }
                        }
                        "convert_macro_to_sequence" => {
                            let mut st = state_for_loop.lock();
                            let steps = convert_macro_to_sequence(&st.config.active_macro);
                            let count = steps.len();
                            st.config.sequence.steps = steps;
                            st.config.mode = AppMode::Sequence;
                            let _ = st.store.save_config(&st.config);
                            sync_pins(&st);
                            st.engine.log("ok", format!("Converted macro to {} sequence steps", count));
                            push_event(&webview, "config_updated", &json!(st.config));
                        }
                        "import_macro_json" => {
                            if let Some(raw_json) = msg.payload.get("json").and_then(|v| v.as_str()) {
                                let mut st = state_for_loop.lock();
                                match serde_json::from_str::<MacroData>(raw_json) {
                                    Ok(mut mac) => {
                                        mac.id = Uuid::new_v4().to_string();
                                        let _ = st.store.save_macro(&mac);
                                        st.config.active_macro = mac.clone();
                                        let _ = st.store.save_config(&st.config);
                                        push_event(&webview, "macro_updated", &json!(mac));
                                        push_event(&webview, "macros_list", &json!(st.store.list_macros()));
                                        st.engine.log("ok", format!("Imported macro '{}'", mac.name));
                                    }
                                    Err(e) => {
                                        push_event(&webview, "toast", &json!({ "level": "error", "message": format!("Invalid macro JSON: {}", e) }));
                                    }
                                }
                            }
                        }
                        "pick_point" => {
                            let purpose = msg
                                .payload
                                .get("purpose")
                                .and_then(|v| v.as_str())
                                .unwrap_or("fixed_point")
                                .to_string();
                            let is_region = msg
                                .payload
                                .get("is_region")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            let mut st = state_for_loop.lock();
                            start_picker_flow(&mut st, &window, &proxy, purpose, is_region);
                        }
                        "capture_hotkey" => {
                            let target = msg
                                .payload
                                .get("target")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            if !target.is_empty() {
                                begin_capture_hotkey(target);
                            }
                        }
                        "cancel_capture_hotkey" => {
                            cancel_capture_hotkey();
                        }
                        "reset_hotkeys" => {
                            let mut st = state_for_loop.lock();
                            st.config.hotkeys = Default::default();
                            update_hotkeys(st.config.hotkeys.clone());
                            let _ = st.store.save_config(&st.config);
                            push_event(&webview, "config_updated", &json!(st.config));
                        }
                        "list_windows" => {
                            let st = state_for_loop.lock();
                            let wins = list_visible_windows(st.main_hwnd);
                            push_event(&webview, "windows_list", &json!(wins));
                        }
                        "focus_window" => {
                            if let Some(h) = msg.payload.get("hwnd").and_then(|v| v.as_u64()) {
                                if h != 0 {
                                    unsafe {
                                        let hwnd = HWND(h as usize as *mut _);
                                        let _ = ShowWindow(hwnd, SW_RESTORE);
                                        let _ = SetForegroundWindow(hwnd);
                                    }
                                }
                            }
                        }
                        "save_profile" => {
                            let name = msg
                                .payload
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Custom Profile")
                                .trim()
                                .to_string();
                            let description = msg
                                .payload
                                .get("description")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Saved configuration")
                                .trim()
                                .to_string();
                            let existing_id = msg
                                .payload
                                .get("id")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty() && !s.starts_with("builtin-"))
                                .map(|s| s.to_string());
                            let mut st = state_for_loop.lock();
                            let prof = ProfileData {
                                id: existing_id.unwrap_or_else(|| format!("prof-{}", Uuid::new_v4())),
                                name: if name.is_empty() { "Custom Profile".to_string() } else { name },
                                description,
                                is_builtin: false,
                                mode: st.config.mode,
                                clicker: st.config.clicker.clone(),
                                sequence: st.config.sequence.clone(),
                                triggers: st.config.triggers.clone(),
                            };
                            match st.store.save_profile(&prof) {
                                Ok(saved) => {
                                    st.config.active_profile_id = saved.id.clone();
                                    let _ = st.store.save_config(&st.config);
                                    let list = st.store.list_profiles();
                                    update_tray_state(
                                        st.engine.get_state(),
                                        0.0,
                                        0,
                                        st.config.prefs.show_mini_hud,
                                        st.config.prefs.show_pin_overlay,
                                        Some(list.clone()),
                                        Some(saved.id.clone()),
                                    );
                                    st.engine.log("ok", format!("Saved profile '{}'", saved.name));
                                    push_event(&webview, "profiles_list", &json!({ "profiles": list, "active_id": saved.id }));
                                }
                                Err(e) => {
                                    push_event(&webview, "toast", &json!({ "level": "error", "message": e }));
                                }
                            }
                        }
                        "load_profile" => {
                            if let Some(id) = msg.payload.get("id").and_then(|v| v.as_str()) {
                                let mut st = state_for_loop.lock();
                                let list = st.store.list_profiles();
                                if let Some(prof) = list.iter().find(|p| p.id == id) {
                                    st.config.active_profile_id = prof.id.clone();
                                    st.config.mode = prof.mode;
                                    st.config.clicker = prof.clicker.clone();
                                    st.config.sequence = prof.sequence.clone();
                                    st.config.triggers = prof.triggers.clone();
                                    if prof.mode != AppMode::Clicker && st.config.prefs.ui_mode == UiMode::Simple {
                                        st.config.prefs.ui_mode = UiMode::Advanced;
                                        let (aw, ah) = (st.config.prefs.adv_width, st.config.prefs.adv_height);
                                        apply_window_ui_mode(&window, UiMode::Advanced, aw, ah);
                                    }
                                    let _ = st.store.save_config(&st.config);
                                    sync_pins(&st);
                                    update_tray_state(
                                        st.engine.get_state(),
                                        0.0,
                                        0,
                                        st.config.prefs.show_mini_hud,
                                        st.config.prefs.show_pin_overlay,
                                        Some(list.clone()),
                                        Some(prof.id.clone()),
                                    );
                                    st.engine.log("ok", format!("Loaded profile '{}'", prof.name));
                                    push_event(&webview, "config_updated", &json!(st.config));
                                }
                            }
                        }
                        "delete_profile" => {
                            if let Some(id) = msg.payload.get("id").and_then(|v| v.as_str()) {
                                let st = state_for_loop.lock();
                                if !id.starts_with("builtin-") {
                                    let _ = st.store.delete_profile(id);
                                    let list = st.store.list_profiles();
                                    update_tray_state(
                                        st.engine.get_state(),
                                        0.0,
                                        0,
                                        st.config.prefs.show_mini_hud,
                                        st.config.prefs.show_pin_overlay,
                                        Some(list.clone()),
                                        Some(st.config.active_profile_id.clone()),
                                    );
                                    push_event(&webview, "profiles_list", &json!({ "profiles": list, "active_id": st.config.active_profile_id }));
                                }
                            }
                        }
                        "import_profile_json" => {
                            if let Some(raw_json) = msg.payload.get("json").and_then(|v| v.as_str()) {
                                let mut st = state_for_loop.lock();
                                match serde_json::from_str::<ProfileData>(raw_json) {
                                    Ok(mut prof) => {
                                        prof.id = format!("prof-{}", Uuid::new_v4());
                                        prof.is_builtin = false;
                                        if let Ok(saved) = st.store.save_profile(&prof) {
                                            st.config.active_profile_id = saved.id.clone();
                                            st.config.mode = saved.mode;
                                            st.config.clicker = saved.clicker.clone();
                                            st.config.sequence = saved.sequence.clone();
                                            st.config.triggers = saved.triggers.clone();
                                            let _ = st.store.save_config(&st.config);
                                            sync_pins(&st);
                                            send_full_state(&webview, &st);
                                            push_event(&webview, "toast", &json!({ "level": "ok", "message": format!("Imported '{}'", saved.name) }));
                                        }
                                    }
                                    Err(e) => {
                                        push_event(&webview, "toast", &json!({ "level": "error", "message": format!("Invalid profile JSON: {}", e) }));
                                    }
                                }
                            }
                        }
                        "set_allow_self_click_temp" => {
                            let allow = msg
                                .payload
                                .get("allow")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            state_for_loop.lock().engine.set_allow_self_click_temp(allow);
                        }
                        "clear_logs" => {
                            state_for_loop.lock().engine.clear_logs();
                        }
                        "reset_stats" => {
                            let mut st = state_for_loop.lock();
                            st.engine.reset_stats();
                            st.config.stats = Default::default();
                            let _ = st.store.save_config(&st.config);
                        }
                        "open_config_dir" => {
                            let dir = state_for_loop
                                .lock()
                                .store
                                .config_path()
                                .parent()
                                .map(|p| p.display().to_string())
                                .unwrap_or_default();
                            if !dir.is_empty() {
                                let w = crate::win_util::to_wide_null(&dir);
                                let op = crate::win_util::to_wide_null("open");
                                unsafe {
                                    let _ = ShellExecuteW(
                                        None,
                                        windows::core::PCWSTR(op.as_ptr()),
                                        windows::core::PCWSTR(w.as_ptr()),
                                        None,
                                        None,
                                        SW_SHOW,
                                    );
                                }
                            }
                        }
                        "probe_pixel_now" => {
                            let x = msg.payload.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                            let y = msg.payload.get("y").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                            let hex = crate::capture::read_pixel_hex(x, y);
                            push_event(&webview, "pixel_sampled", &json!({ "x": x, "y": y, "hex": hex }));
                        }
                        "exit" => {
                            let mut st = state_for_loop.lock();
                            st.exiting = true;
                            st.engine.panic_stop(false);
                            let _ = st.store.save_config(&st.config);
                            drop(st);
                            stop_hooks();
                            destroy_tray();
                            *control_flow = ControlFlow::Exit;
                        }
                        _ => {
                            let _ = BindingKind::Key;
                            let _ = EngineState::Idle;
                        }
                    }
                }
            },
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MacroEvent;

    #[test]
    fn macro_to_sequence_preserves_delays_and_detects_drag() {
        let m = MacroData {
            events: vec![
                MacroEvent {
                    id: "1".into(),
                    delay_ms: 0.0,
                    kind: MacroEventKind::MouseDown,
                    x: 100,
                    y: 100,
                    button: Some(MouseButtonKind::Left),
                    delta: 0,
                    vk: 0,
                    scan: 0,
                    extended: false,
                    key_name: String::new(),
                },
                MacroEvent {
                    id: "2".into(),
                    delay_ms: 35.0,
                    kind: MacroEventKind::MouseUp,
                    x: 102,
                    y: 101,
                    button: Some(MouseButtonKind::Left),
                    delta: 0,
                    vk: 0,
                    scan: 0,
                    extended: false,
                    key_name: String::new(),
                },
                MacroEvent {
                    id: "3".into(),
                    delay_ms: 400.0,
                    kind: MacroEventKind::MouseDown,
                    x: 200,
                    y: 200,
                    button: Some(MouseButtonKind::Left),
                    delta: 0,
                    vk: 0,
                    scan: 0,
                    extended: false,
                    key_name: String::new(),
                },
                MacroEvent {
                    id: "4".into(),
                    delay_ms: 150.0,
                    kind: MacroEventKind::MouseUp,
                    x: 500,
                    y: 200,
                    button: Some(MouseButtonKind::Left),
                    delta: 0,
                    vk: 0,
                    scan: 0,
                    extended: false,
                    key_name: String::new(),
                },
            ],
            ..MacroData::default()
        };
        let steps = convert_macro_to_sequence(&m);
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].kind, SequenceStepKind::Click);
        assert!((steps[0].delay_after_ms - 400.0).abs() < 1e-6);
        assert_eq!(steps[1].kind, SequenceStepKind::Drag);
        assert_eq!(steps[1].end_x, 500);
        assert_eq!(steps[1].end_y, 200);
    }

    #[test]
    fn clamp_window_origin_keeps_window_on_virtual_screen() {
        // Window extending beyond right and bottom edges
        assert_eq!(
            clamp_window_origin(1500, 900, 1220, 810, 0, 0, 1920, 1080),
            (700, 270)
        );
        // Window left/top of a secondary monitor on negative X
        assert_eq!(
            clamp_window_origin(-2500, -100, 1220, 810, -1920, 0, 3840, 1080),
            (-1920, 0)
        );
        // Already inside bounds
        assert_eq!(
            clamp_window_origin(120, 80, 1220, 810, 0, 0, 1920, 1080),
            (120, 80)
        );
        // Window larger than viewport pins to origin
        assert_eq!(
            clamp_window_origin(100, 100, 2000, 1200, 0, 0, 1920, 1080),
            (0, 0)
        );
    }

    #[test]
    fn ui_mode_defaults_to_simple_and_roundtrips_serde() {
        let prefs = crate::models::AppPreferences::default();
        assert_eq!(prefs.ui_mode, UiMode::Simple);
        assert_eq!(prefs.adv_width, 1220);
        assert_eq!(prefs.adv_height, 810);
        let j = serde_json::to_string(&UiMode::Advanced).unwrap();
        assert_eq!(j, "\"advanced\"");
        let parsed: UiMode = serde_json::from_str("\"simple\"").unwrap();
        assert_eq!(parsed, UiMode::Simple);
        // Old config without ui_mode deserializes safely to Simple
        let old: crate::models::AppPreferences = serde_json::from_str("{}").unwrap();
        assert_eq!(old.ui_mode, UiMode::Simple);
    }
}
