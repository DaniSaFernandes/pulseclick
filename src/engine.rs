use crate::capture::{
    active_foreground_info, client_to_screen_pt, idle_duration_seconds, is_point_inside_hwnd,
    is_window_alive, read_pixel_rgb,
};
use crate::hooks::{hook_state, now_unix_ms};
use crate::input::{
    get_cursor_pos, move_cursor_instant, move_cursor_styled, perform_click_action,
    post_key_vk, post_mouse_drag, post_mouse_move, precise_sleep_us, release_all_inputs,
    send_key_raw, send_key_vk, send_modifiers, send_mouse_button, send_mouse_wheel,
    take_input_blocked_flag, type_unicode_text,
};
use crate::models::{
    AppConfig, AppMode, ClickType, ClickerSettings, EngineState, InputBackend,
    JitterDistribution, LocationMode, LogEntry, MacroEventKind, MovementStyle, PersistentStats,
    PixelProbeResult, PixelTriggerConfig, PixelTriggerMode, RepeatMode, SequenceSettings,
    SequenceStepKind, SmartTriggersConfig, TelemetrySnapshot,
};
use crate::win_util::{color_distance, format_hex_color, parse_hex_color, play_cue};
use chrono::{Local, NaiveTime};
use parking_lot::Mutex;
use rand::Rng;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};

struct TimerPeriodGuard(bool);
impl TimerPeriodGuard {
    fn acquire() -> Self {
        unsafe {
            let ok = timeBeginPeriod(1) == 0;
            Self(ok)
        }
    }
}
impl Drop for TimerPeriodGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
}

pub struct EngineRuntime {
    stop_flag: AtomicBool,
    paused_flag: AtomicBool,
    running_flag: AtomicBool,
    self_hwnd: AtomicU64,
    allow_self_click_temp: AtomicBool,

    state: Mutex<EngineState>,
    active_mode: Mutex<AppMode>,
    status_detail: Mutex<String>,
    session_clicks: AtomicU64,
    current_loop: AtomicU64,
    active_step_index: AtomicI32,
    countdown_remaining: Mutex<f64>,
    last_click_interval_ms: Mutex<f64>,
    click_timestamps: Mutex<VecDeque<Instant>>,
    session_start: Mutex<Option<Instant>>,
    peak_cps: Mutex<f64>,
    avg_cps: Mutex<f64>,
    elapsed_sec: Mutex<f64>,
    logs: Mutex<VecDeque<LogEntry>>,
    stats: Mutex<PersistentStats>,
    stats_dirty: AtomicBool,
    input_blocked_warning: AtomicBool,
    worker_handle: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl EngineRuntime {
    pub fn new(initial_stats: PersistentStats) -> Arc<Self> {
        let rt = Arc::new(Self {
            stop_flag: AtomicBool::new(false),
            paused_flag: AtomicBool::new(false),
            running_flag: AtomicBool::new(false),
            self_hwnd: AtomicU64::new(0),
            allow_self_click_temp: AtomicBool::new(false),
            state: Mutex::new(EngineState::Idle),
            active_mode: Mutex::new(AppMode::Clicker),
            status_detail: Mutex::new("Ready".to_string()),
            session_clicks: AtomicU64::new(0),
            current_loop: AtomicU64::new(0),
            active_step_index: AtomicI32::new(-1),
            countdown_remaining: Mutex::new(0.0),
            last_click_interval_ms: Mutex::new(0.0),
            click_timestamps: Mutex::new(VecDeque::with_capacity(512)),
            session_start: Mutex::new(None),
            peak_cps: Mutex::new(0.0),
            avg_cps: Mutex::new(0.0),
            elapsed_sec: Mutex::new(0.0),
            logs: Mutex::new(VecDeque::with_capacity(120)),
            stats: Mutex::new(initial_stats),
            stats_dirty: AtomicBool::new(false),
            input_blocked_warning: AtomicBool::new(false),
            worker_handle: Mutex::new(None),
        });
        rt.log("info", "PulseClick engine initialized");
        rt
    }

    pub fn set_self_hwnd(&self, hwnd: u64) {
        self.self_hwnd.store(hwnd, Ordering::Relaxed);
    }

    pub fn set_allow_self_click_temp(&self, allow: bool) {
        self.allow_self_click_temp.store(allow, Ordering::Relaxed);
    }

    pub fn is_running(&self) -> bool {
        self.running_flag.load(Ordering::Acquire)
    }

    pub fn get_state(&self) -> EngineState {
        if hook_state().recording.load(Ordering::Acquire) {
            return EngineState::Recording;
        }
        *self.state.lock()
    }

    pub fn log(&self, level: &str, message: impl Into<String>) {
        let mut logs = self.logs.lock();
        if logs.len() >= 100 {
            logs.pop_front();
        }
        logs.push_back(LogEntry {
            ts: Local::now().format("%H:%M:%S").to_string(),
            level: level.to_string(),
            message: message.into(),
        });
    }

    pub fn clear_logs(&self) {
        self.logs.lock().clear();
    }

    pub fn take_dirty_stats(&self) -> Option<PersistentStats> {
        if self.stats_dirty.swap(false, Ordering::AcqRel) {
            Some(self.stats.lock().clone())
        } else {
            None
        }
    }

    pub fn reset_stats(&self) {
        *self.stats.lock() = PersistentStats::default();
        self.session_clicks.store(0, Ordering::Relaxed);
        *self.peak_cps.lock() = 0.0;
        *self.avg_cps.lock() = 0.0;
        *self.elapsed_sec.lock() = 0.0;
        self.click_timestamps.lock().clear();
        self.stats_dirty.store(true, Ordering::Release);
        self.log("info", "Statistics reset");
    }

    pub fn start(self: &Arc<Self>, cfg: AppConfig, override_mode: Option<AppMode>) {
        if self.running_flag.load(Ordering::Acquire) {
            return;
        }
        // Clean previous thread handle if finished
        if let Some(h) = self.worker_handle.lock().take() {
            let _ = h.join();
        }
        let mode = override_mode.unwrap_or(cfg.mode);
        self.stop_flag.store(false, Ordering::Release);
        self.paused_flag.store(false, Ordering::Release);
        self.running_flag.store(true, Ordering::Release);
        self.input_blocked_warning.store(false, Ordering::Release);
        let _ = take_input_blocked_flag();
        self.session_clicks.store(0, Ordering::Relaxed);
        self.current_loop.store(0, Ordering::Relaxed);
        self.active_step_index.store(-1, Ordering::Relaxed);
        *self.active_mode.lock() = mode;
        *self.peak_cps.lock() = 0.0;
        *self.avg_cps.lock() = 0.0;
        *self.elapsed_sec.lock() = 0.0;
        *self.last_click_interval_ms.lock() = 0.0;
        *self.countdown_remaining.lock() = 0.0;
        self.click_timestamps.lock().clear();
        *self.session_start.lock() = Some(Instant::now());
        {
            let mut st = self.stats.lock();
            st.lifetime_sessions += 1;
        }
        self.stats_dirty.store(true, Ordering::Release);

        if cfg.prefs.sound_cues {
            play_cue("start");
        }

        let me = Arc::clone(self);
        let handle = std::thread::Builder::new()
            .name("pulseclick-engine".to_string())
            .spawn(move || {
                let _timer_guard = TimerPeriodGuard::acquire();
                me.run_worker(cfg, mode);
                release_all_inputs();
                me.active_step_index.store(-1, Ordering::Relaxed);
                *me.countdown_remaining.lock() = 0.0;
                *me.state.lock() = EngineState::Idle;
                me.running_flag.store(false, Ordering::Release);
                me.stats_dirty.store(true, Ordering::Release);
            })
            .ok();
        *self.worker_handle.lock() = handle;
    }

    pub fn stop(&self, sound: bool, reason: &str) {
        if !self.running_flag.load(Ordering::Acquire) {
            return;
        }
        self.stop_flag.store(true, Ordering::Release);
        self.paused_flag.store(false, Ordering::Release);
        *self.status_detail.lock() = reason.to_string();
        self.log("info", reason);
        if sound {
            play_cue("stop");
        }
    }

    pub fn panic_stop(&self, sound: bool) {
        self.stop_flag.store(true, Ordering::Release);
        self.paused_flag.store(false, Ordering::Release);
        release_all_inputs();
        *self.status_detail.lock() = "Emergency panic stop triggered".to_string();
        self.log("warn", "Emergency panic stop triggered — all inputs released");
        if sound {
            play_cue("panic");
        }
    }

    pub fn toggle_pause(&self, sound: bool) {
        if !self.running_flag.load(Ordering::Acquire) {
            return;
        }
        let was_paused = self.paused_flag.load(Ordering::Acquire);
        let next = !was_paused;
        self.paused_flag.store(next, Ordering::Release);
        if next {
            release_all_inputs();
            *self.state.lock() = EngineState::Paused;
            *self.status_detail.lock() = "Paused by user".to_string();
            self.log("info", "Paused");
        } else {
            *self.state.lock() = EngineState::Running;
            *self.status_detail.lock() = "Running".to_string();
            self.log("info", "Resumed");
        }
        if sound {
            play_cue("pause");
        }
    }

    fn set_state(&self, state: EngineState, detail: impl Into<String>) {
        *self.state.lock() = state;
        *self.status_detail.lock() = detail.into();
    }

    fn record_click_metric(&self, count: u64) {
        let now = Instant::now();
        let total = self.session_clicks.fetch_add(count, Ordering::Relaxed) + count;
        let mut q = self.click_timestamps.lock();
        if let Some(&prev) = q.back() {
            let dt = now.duration_since(prev).as_secs_f64() * 1000.0;
            *self.last_click_interval_ms.lock() = (dt * 100.0).round() / 100.0;
        }
        for _ in 0..count.min(10) {
            q.push_back(now);
        }
        while let Some(&front) = q.front() {
            if now.duration_since(front) > Duration::from_secs(1) {
                q.pop_front();
            } else {
                break;
            }
        }
        let live = q.len() as f64;
        drop(q);

        let mut peak = self.peak_cps.lock();
        if live > *peak {
            *peak = live;
        }
        let mut stats = self.stats.lock();
        stats.lifetime_clicks += count;
        if live > stats.all_time_peak_cps {
            stats.all_time_peak_cps = live;
        }
        if let Some(st) = *self.session_start.lock() {
            let el = st.elapsed().as_secs_f64();
            *self.elapsed_sec.lock() = el;
            if el > 0.05 {
                *self.avg_cps.lock() = total as f64 / el;
            }
        }
    }

    fn check_failsafe_and_schedule(&self, cfg: &AppConfig) -> bool {
        if self.stop_flag.load(Ordering::Relaxed) {
            return false;
        }
        if cfg.prefs.failsafe_corner {
            let (cx, cy) = get_cursor_pos();
            if cx <= 2 && cy <= 2 {
                self.stop_flag.store(true, Ordering::Release);
                self.log("warn", "Fail-safe corner (0,0) hit — emergency stopped!");
                *self.status_detail.lock() = "Fail-safe corner stop".to_string();
                if cfg.prefs.sound_cues {
                    play_cue("panic");
                }
                return false;
            }
        }
        if cfg.triggers.schedule_enabled && cfg.triggers.schedule_stop_enabled {
            let stop_norm = normalize_hms(&cfg.triggers.schedule_stop_time);
            if let Ok(stop_t) = NaiveTime::parse_from_str(&stop_norm, "%H:%M:%S") {
                let now_t = Local::now().time();
                let start_t = NaiveTime::parse_from_str(
                    &normalize_hms(&cfg.triggers.schedule_start_time),
                    "%H:%M:%S",
                )
                .ok();
                if time_reached_stop(now_t, stop_t, start_t) {
                    self.stop_flag.store(true, Ordering::Release);
                    self.log("info", format!("Reached scheduled stop time ({})", stop_norm));
                    *self.status_detail.lock() = "Scheduled stop reached".to_string();
                    return false;
                }
            }
        }
        true
    }

    fn wait_for_initial_gates(&self, cfg: &AppConfig, mode: AppMode) -> bool {
        let start_delay = match mode {
            AppMode::Clicker => cfg.clicker.start_delay_sec,
            AppMode::Sequence => cfg.sequence.start_delay_sec,
            AppMode::Macro => cfg.active_macro.start_delay_sec,
        };
        if start_delay > 0.05 {
            let end = Instant::now() + Duration::from_secs_f64(start_delay);
            self.set_state(EngineState::Countdown, "Countdown starting...");
            while Instant::now() < end {
                if self.stop_flag.load(Ordering::Relaxed) {
                    return false;
                }
                let rem = end.saturating_duration_since(Instant::now()).as_secs_f64();
                *self.countdown_remaining.lock() = (rem * 10.0).round() / 10.0;
                *self.status_detail.lock() = format!("Starting in {:.1}s", rem);
                std::thread::sleep(Duration::from_millis(40));
            }
            *self.countdown_remaining.lock() = 0.0;
        }

        // Scheduled start time gate
        if cfg.triggers.schedule_enabled && !cfg.triggers.schedule_start_time.trim().is_empty() {
            let target = normalize_hms(&cfg.triggers.schedule_start_time);
            let now_str = Local::now().format("%H:%M:%S").to_string();
            if !target.is_empty() && now_str != target {
                self.set_state(
                    EngineState::WaitingTrigger,
                    format!("Waiting for schedule {}", target),
                );
                self.log("info", format!("Waiting for scheduled start at {}", target));
                while !self.stop_flag.load(Ordering::Relaxed) {
                    let cur = Local::now().format("%H:%M:%S").to_string();
                    if cur == target {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                if self.stop_flag.load(Ordering::Relaxed) {
                    return false;
                }
            }
        }

        // Idle trigger gate
        if cfg.triggers.idle_start_enabled && cfg.triggers.idle_start_seconds > 0 {
            let req = cfg.triggers.idle_start_seconds as f64;
            while !self.stop_flag.load(Ordering::Relaxed) {
                let idle = idle_duration_seconds();
                if idle >= req {
                    break;
                }
                self.set_state(
                    EngineState::WaitingTrigger,
                    format!("Waiting for idle ({:.0}s / {:.0}s)", idle, req),
                );
                std::thread::sleep(Duration::from_millis(200));
            }
            if self.stop_flag.load(Ordering::Relaxed) {
                return false;
            }
        }

        // Pixel "WaitUntil*" gates
        match cfg.triggers.pixel.mode {
            PixelTriggerMode::WaitUntilMatchThenStart => {
                self.set_state(EngineState::WaitingTrigger, "Waiting for pixel match...");
                while !self.stop_flag.load(Ordering::Relaxed) {
                    if pixel_matches(&cfg.triggers.pixel) {
                        self.log("ok", "Pixel trigger matched — starting!");
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(
                        cfg.triggers.pixel.poll_interval_ms.max(10) as u64,
                    ));
                }
            }
            PixelTriggerMode::WaitUntilChangeThenStart => {
                let base = read_pixel_rgb(cfg.triggers.pixel.x, cfg.triggers.pixel.y);
                self.set_state(
                    EngineState::WaitingTrigger,
                    format!(
                        "Waiting for pixel change from {}",
                        format_hex_color(base.0, base.1, base.2)
                    ),
                );
                while !self.stop_flag.load(Ordering::Relaxed) {
                    let cur = read_pixel_rgb(cfg.triggers.pixel.x, cfg.triggers.pixel.y);
                    if color_distance(base, cur) > cfg.triggers.pixel.tolerance as f64 {
                        self.log("ok", "Pixel changed — starting!");
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(
                        cfg.triggers.pixel.poll_interval_ms.max(10) as u64,
                    ));
                }
            }
            _ => {}
        }

        !self.stop_flag.load(Ordering::Relaxed)
    }

    fn wait_while_gated(
        &self,
        triggers: &SmartTriggersConfig,
        expected_last_pos: &mut (i32, i32),
        user_pause_until: &mut Option<Instant>,
    ) -> bool {
        loop {
            if self.stop_flag.load(Ordering::Relaxed) {
                return false;
            }
            if self.paused_flag.load(Ordering::Acquire) {
                self.set_state(EngineState::Paused, "Paused by user");
                std::thread::sleep(Duration::from_millis(30));
                continue;
            }
            // User physical mouse move auto-pause
            if triggers.auto_pause_on_mouse_move {
                if let Some(until) = *user_pause_until {
                    if Instant::now() < until {
                        let rem = until.saturating_duration_since(Instant::now()).as_secs_f64();
                        self.set_state(
                            EngineState::Paused,
                            format!("User moved mouse — resuming in {:.1}s", rem),
                        );
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    } else {
                        *user_pause_until = None;
                        *expected_last_pos = get_cursor_pos();
                    }
                } else {
                    let last_move_ms = hook_state()
                        .last_user_mouse_move_ms
                        .load(Ordering::Relaxed);
                    if now_unix_ms().saturating_sub(last_move_ms) < 250 {
                        let mx = hook_state().last_user_mouse_x.load(Ordering::Relaxed);
                        let my = hook_state().last_user_mouse_y.load(Ordering::Relaxed);
                        let dx = (mx - expected_last_pos.0) as f64;
                        let dy = (my - expected_last_pos.1) as f64;
                        if (dx * dx + dy * dy).sqrt() > triggers.mouse_move_threshold_px as f64 {
                            *user_pause_until = Some(
                                Instant::now()
                                    + Duration::from_secs_f64(
                                        triggers.mouse_move_resume_sec.max(0.5),
                                    ),
                            );
                            continue;
                        }
                    }
                }
            }

            // Target window checks
            if triggers.window.enabled && triggers.window.hwnd != 0 {
                if !is_window_alive(triggers.window.hwnd) && triggers.window.stop_when_closed {
                    self.stop_flag.store(true, Ordering::Release);
                    self.log("warn", "Target window was closed — stopping");
                    *self.status_detail.lock() = "Target window closed".to_string();
                    return false;
                }
                if triggers.window.pause_when_unfocused {
                    let (fg_hwnd, fg_title) = active_foreground_info();
                    let matches_hwnd = fg_hwnd == triggers.window.hwnd;
                    let matches_filter = !triggers.window.title_filter.trim().is_empty()
                        && fg_title
                            .to_lowercase()
                            .contains(&triggers.window.title_filter.to_lowercase());
                    if !matches_hwnd && !matches_filter {
                        self.set_state(
                            EngineState::WaitingTrigger,
                            format!("Waiting for focus: {}", triggers.window.title),
                        );
                        std::thread::sleep(Duration::from_millis(60));
                        continue;
                    }
                }
            }

            // Pixel runtime triggers
            match triggers.pixel.mode {
                PixelTriggerMode::ClickWhileMatch => {
                    if !pixel_matches(&triggers.pixel) {
                        self.set_state(
                            EngineState::WaitingTrigger,
                            "Waiting for pixel match...",
                        );
                        std::thread::sleep(Duration::from_millis(
                            triggers.pixel.poll_interval_ms.max(10) as u64,
                        ));
                        continue;
                    }
                }
                PixelTriggerMode::ClickWhileMismatch => {
                    if pixel_matches(&triggers.pixel) {
                        self.set_state(
                            EngineState::WaitingTrigger,
                            "Paused while pixel matches",
                        );
                        std::thread::sleep(Duration::from_millis(
                            triggers.pixel.poll_interval_ms.max(10) as u64,
                        ));
                        continue;
                    }
                }
                PixelTriggerMode::StopOnMatch => {
                    if pixel_matches(&triggers.pixel) {
                        self.stop_flag.store(true, Ordering::Release);
                        self.log("ok", "Pixel matched — auto-stopped!");
                        *self.status_detail.lock() = "Auto-stopped on pixel match".to_string();
                        return false;
                    }
                }
                PixelTriggerMode::StopOnMismatch => {
                    if !pixel_matches(&triggers.pixel) {
                        self.stop_flag.store(true, Ordering::Release);
                        self.log("ok", "Pixel changed — auto-stopped!");
                        *self.status_detail.lock() = "Auto-stopped on pixel mismatch".to_string();
                        return false;
                    }
                }
                _ => {}
            }

            return true;
        }
    }

    fn run_worker(&self, cfg: AppConfig, mode: AppMode) {
        let mode_label = match mode {
            AppMode::Clicker => "Clicker",
            AppMode::Sequence => "Sequence",
            AppMode::Macro => "Macro",
        };
        self.log("ok", format!("Started {} mode", mode_label));

        let run_start = Instant::now();
        if !self.wait_for_initial_gates(&cfg, mode) {
            return;
        }
        // Reset session_start after gates so avg CPS reflects actual clicking time
        let active_start = Instant::now();
        *self.session_start.lock() = Some(active_start);
        self.set_state(EngineState::Running, format!("Running {}", mode_label));

        match mode {
            AppMode::Clicker => self.run_clicker_loop(&cfg, active_start),
            AppMode::Sequence => self.run_sequence_loop(&cfg, active_start),
            AppMode::Macro => self.run_macro_loop(&cfg, active_start),
        }

        let total_active = active_start.elapsed().as_secs_f64();
        *self.elapsed_sec.lock() = total_active;
        self.stats.lock().lifetime_runtime_sec += run_start.elapsed().as_secs_f64();
        let clicks = self.session_clicks.load(Ordering::Relaxed);
        self.log(
            "info",
            format!(
                "Stopped {} — {} clicks in {:.1}s",
                mode_label, clicks, total_active
            ),
        );
    }

    fn run_clicker_loop(&self, cfg: &AppConfig, active_start: Instant) {
        let c = &cfg.clicker;
        let mut clicks_done: u64 = 0;
        let mut burst_counter: u32 = 0;
        let mut expected_pos = get_cursor_pos();
        let mut user_pause_until: Option<Instant> = None;
        let mut hold_sent = false;
        let mut was_paused = false;
        let spin = cfg.prefs.high_precision_spin;

        loop {
            if !self.check_failsafe_and_schedule(cfg) {
                break;
            }
            if !self.wait_while_gated(&cfg.triggers, &mut expected_pos, &mut user_pause_until) {
                break;
            }
            if was_paused {
                // Re-press Hold button cleanly after resuming from Pause
                hold_sent = false;
                was_paused = false;
            }
            if self.paused_flag.load(Ordering::Acquire) {
                was_paused = true;
            }
            match c.repeat_mode {
                RepeatMode::Count if clicks_done >= c.repeat_count => {
                    *self.status_detail.lock() = format!("Completed {} clicks", clicks_done);
                    break;
                }
                RepeatMode::Duration
                    if active_start.elapsed() >= Duration::from_secs(c.repeat_duration_sec) =>
                {
                    *self.status_detail.lock() = "Duration completed".to_string();
                    break;
                }
                _ => {}
            }

            self.set_state(EngineState::Running, "Clicking...");

            // Special Hold mode: press once and wait until stop/pause
            if c.click_type == ClickType::Hold {
                if !hold_sent {
                    let (tx, ty) = resolve_clicker_target(c, &cfg.triggers);
                    let self_hwnd = self.self_hwnd.load(Ordering::Relaxed);
                    let allow_self = self.allow_self_click_temp.load(Ordering::Relaxed);
                    let skip_self = cfg.prefs.anti_self_click
                        && !allow_self
                        && c.backend != InputBackend::PostMessage
                        && is_point_inside_hwnd(self_hwnd, tx, ty);
                    if !skip_self {
                        let target_hwnd = if c.backend == InputBackend::PostMessage {
                            HWND(cfg.triggers.window.hwnd as usize as *mut _)
                        } else {
                            HWND::default()
                        };
                        if c.location_mode != LocationMode::CurrentCursor {
                            move_cursor_styled(
                                tx,
                                ty,
                                c.movement_style,
                                c.move_duration_ms,
                                c.backend,
                                &self.stop_flag,
                            );
                        }
                        perform_click_action(
                            c.button,
                            ClickType::Hold,
                            c.scroll_notches,
                            0.0,
                            &c.modifiers,
                            c.backend,
                            target_hwnd,
                            tx,
                            ty,
                            &self.stop_flag,
                            spin,
                        );
                        hold_sent = true;
                        self.record_click_metric(1);
                    } else {
                        *self.status_detail.lock() = "Paused over PulseClick (move cursor to target)".to_string();
                    }
                }
                if self.paused_flag.load(Ordering::Acquire) {
                    hold_sent = false;
                }
                std::thread::sleep(Duration::from_millis(25));
                continue;
            }

            let orig_pos = get_cursor_pos();
            let (tx, ty) = resolve_clicker_target(c, &cfg.triggers);
            let self_hwnd = self.self_hwnd.load(Ordering::Relaxed);
            let allow_self = self.allow_self_click_temp.load(Ordering::Relaxed);
            let skip_self = cfg.prefs.anti_self_click
                && !allow_self
                && c.backend != InputBackend::PostMessage
                && is_point_inside_hwnd(self_hwnd, tx, ty);

            if !skip_self {
                let target_hwnd = if c.backend == InputBackend::PostMessage {
                    HWND(cfg.triggers.window.hwnd as usize as *mut _)
                } else {
                    HWND::default()
                };
                if c.location_mode != LocationMode::CurrentCursor || c.position_jitter_px > 0 {
                    if !move_cursor_styled(
                        tx,
                        ty,
                        c.movement_style,
                        c.move_duration_ms,
                        c.backend,
                        &self.stop_flag,
                    ) {
                        break;
                    }
                    expected_pos = (tx, ty);
                }
                let hold_ms = sample_hold_ms(c);
                perform_click_action(
                    c.button,
                    c.click_type,
                    c.scroll_notches,
                    hold_ms,
                    &c.modifiers,
                    c.backend,
                    target_hwnd,
                    tx,
                    ty,
                    &self.stop_flag,
                    spin,
                );
                if c.return_cursor && c.location_mode != LocationMode::CurrentCursor {
                    move_cursor_instant(orig_pos.0, orig_pos.1, c.backend);
                    expected_pos = orig_pos;
                }
                clicks_done += 1;
                self.record_click_metric(1);
            } else {
                *self.status_detail.lock() = "Paused over PulseClick (move cursor to target)".to_string();
                expected_pos = get_cursor_pos();
            }

            // Compute next wait interval (accurate overhead deduction for Multi-Click & Burst)
            let mut interval_us = sample_interval_us(c, active_start.elapsed().as_secs_f64());
            let mut is_burst_cooldown = false;
            if c.burst_enabled {
                burst_counter += 1;
                if burst_counter >= c.burst_count.max(1) {
                    burst_counter = 0;
                    interval_us = (c.burst_cooldown_ms.max(1.0) * 1000.0) as u64;
                    is_burst_cooldown = true;
                }
            }
            let wait_us = if is_burst_cooldown || skip_self {
                interval_us.max(500)
            } else {
                let overhead_us = action_overhead_us(c.click_type, c.hold_duration_ms);
                if interval_us > overhead_us + 200 {
                    interval_us - overhead_us
                } else {
                    100
                }
            };
            precise_sleep_us(wait_us, &self.stop_flag, spin);
        }
    }

    fn run_sequence_loop(&self, cfg: &AppConfig, active_start: Instant) {
        let seq: &SequenceSettings = &cfg.sequence;
        let enabled_steps: Vec<(usize, &_)> = seq
            .steps
            .iter()
            .enumerate()
            .filter(|(_, s)| s.enabled)
            .collect();
        if enabled_steps.is_empty() {
            self.log("warn", "Sequence has no enabled steps");
            *self.status_detail.lock() = "No enabled sequence steps".to_string();
            return;
        }
        let mut loop_idx: u64 = 0;
        let mut expected_pos = get_cursor_pos();
        let mut user_pause_until: Option<Instant> = None;
        let spin = cfg.prefs.high_precision_spin;

        loop {
            if !self.check_failsafe_and_schedule(cfg) {
                break;
            }
            match seq.repeat_mode {
                RepeatMode::Count if loop_idx >= seq.repeat_count => {
                    *self.status_detail.lock() = format!("Finished {} loops", loop_idx);
                    break;
                }
                RepeatMode::Duration
                    if active_start.elapsed() >= Duration::from_secs(seq.repeat_duration_sec) =>
                {
                    *self.status_detail.lock() = "Sequence duration finished".to_string();
                    break;
                }
                _ => {}
            }

            loop_idx += 1;
            self.current_loop.store(loop_idx, Ordering::Relaxed);
            let orig_cursor = get_cursor_pos();

            for &(orig_i, step) in &enabled_steps {
                if !self.check_failsafe_and_schedule(cfg) {
                    return;
                }
                if !self.wait_while_gated(&cfg.triggers, &mut expected_pos, &mut user_pause_until) {
                    return;
                }
                self.active_step_index.store(orig_i as i32, Ordering::Relaxed);
                self.set_state(
                    EngineState::Running,
                    format!("Step #{}: {}", orig_i + 1, step.label),
                );

                for _rep in 0..step.repeat.max(1) {
                    if self.stop_flag.load(Ordering::Relaxed) {
                        return;
                    }
                    let (mut tx, mut ty) = if step.use_current_cursor {
                        get_cursor_pos()
                    } else if step.window_relative && cfg.triggers.window.hwnd != 0 {
                        client_to_screen_pt(cfg.triggers.window.hwnd, step.x, step.y)
                            .unwrap_or((step.x, step.y))
                    } else {
                        (step.x, step.y)
                    };
                    if step.position_jitter_px > 0 && !step.use_current_cursor {
                        let r = step.position_jitter_px as i32;
                        let mut rng = rand::thread_rng();
                        tx += rng.gen_range(-r..=r);
                        ty += rng.gen_range(-r..=r);
                    }
                    let target_hwnd = if seq.backend == InputBackend::PostMessage {
                        HWND(cfg.triggers.window.hwnd as usize as *mut _)
                    } else {
                        HWND::default()
                    };

                    match step.kind {
                        SequenceStepKind::Click => {
                            if !step.use_current_cursor {
                                move_cursor_styled(
                                    tx,
                                    ty,
                                    step.movement_style,
                                    step.move_duration_ms,
                                    seq.backend,
                                    &self.stop_flag,
                                );
                                expected_pos = (tx, ty);
                            }
                            perform_click_action(
                                step.button,
                                step.click_type,
                                step.scroll_notches,
                                step.hold_duration_ms,
                                &step.modifiers,
                                seq.backend,
                                target_hwnd,
                                tx,
                                ty,
                                &self.stop_flag,
                                spin,
                            );
                            self.record_click_metric(1);
                        }
                        SequenceStepKind::Move => {
                            move_cursor_styled(
                                tx,
                                ty,
                                step.movement_style,
                                step.move_duration_ms,
                                seq.backend,
                                &self.stop_flag,
                            );
                            expected_pos = (tx, ty);
                        }
                        SequenceStepKind::Drag => {
                            let (ex, ey) = if step.window_relative && cfg.triggers.window.hwnd != 0
                            {
                                client_to_screen_pt(cfg.triggers.window.hwnd, step.end_x, step.end_y)
                                    .unwrap_or((step.end_x, step.end_y))
                            } else {
                                (step.end_x, step.end_y)
                            };
                            if seq.backend == InputBackend::PostMessage && !target_hwnd.0.is_null()
                            {
                                post_mouse_drag(
                                    target_hwnd,
                                    step.button,
                                    tx,
                                    ty,
                                    ex,
                                    ey,
                                    step.move_duration_ms.max(80),
                                    &self.stop_flag,
                                );
                            } else {
                                move_cursor_styled(
                                    tx,
                                    ty,
                                    MovementStyle::Instant,
                                    0,
                                    seq.backend,
                                    &self.stop_flag,
                                );
                                send_mouse_button(step.button, true, seq.backend);
                                precise_sleep_us(40_000, &self.stop_flag, spin);
                                move_cursor_styled(
                                    ex,
                                    ey,
                                    step.movement_style,
                                    step.move_duration_ms.max(80),
                                    seq.backend,
                                    &self.stop_flag,
                                );
                                precise_sleep_us(40_000, &self.stop_flag, spin);
                                send_mouse_button(step.button, false, seq.backend);
                            }
                            expected_pos = (ex, ey);
                            self.record_click_metric(1);
                        }
                        SequenceStepKind::Scroll => {
                            if !step.use_current_cursor {
                                move_cursor_styled(
                                    tx,
                                    ty,
                                    step.movement_style,
                                    step.move_duration_ms,
                                    seq.backend,
                                    &self.stop_flag,
                                );
                                expected_pos = (tx, ty);
                            }
                            let ctype = match step.click_type {
                                ClickType::ScrollUp
                                | ClickType::ScrollDown
                                | ClickType::ScrollLeft
                                | ClickType::ScrollRight => step.click_type,
                                _ => ClickType::ScrollDown,
                            };
                            perform_click_action(
                                step.button,
                                ctype,
                                step.scroll_notches,
                                0.0,
                                &step.modifiers,
                                seq.backend,
                                target_hwnd,
                                tx,
                                ty,
                                &self.stop_flag,
                                spin,
                            );
                            self.record_click_metric(1);
                        }
                        SequenceStepKind::Wait => {
                            let ms = sample_range_ms(step.delay_after_ms, step.delay_max_ms);
                            precise_sleep_us((ms * 1000.0) as u64, &self.stop_flag, spin);
                            continue;
                        }
                        SequenceStepKind::KeyPress => {
                            if step.key_vk > 0 {
                                if seq.backend == InputBackend::PostMessage && !target_hwnd.0.is_null() {
                                    post_key_vk(target_hwnd, step.key_vk, true);
                                    precise_sleep_us(
                                        (step.hold_duration_ms.max(10.0) * 1000.0) as u64,
                                        &self.stop_flag,
                                        spin,
                                    );
                                    post_key_vk(target_hwnd, step.key_vk, false);
                                } else {
                                    send_modifiers(&step.modifiers, true, seq.backend);
                                    send_key_vk(step.key_vk, true, seq.backend);
                                    precise_sleep_us(
                                        (step.hold_duration_ms.max(10.0) * 1000.0) as u64,
                                        &self.stop_flag,
                                        spin,
                                    );
                                    send_key_vk(step.key_vk, false, seq.backend);
                                    send_modifiers(&step.modifiers, false, seq.backend);
                                }
                                self.record_click_metric(1);
                            }
                        }
                        SequenceStepKind::TypeText => {
                            type_unicode_text(&step.text, &self.stop_flag, 8);
                            self.record_click_metric(1);
                        }
                        SequenceStepKind::WaitPixel => {
                            let target_rgb = parse_hex_color(&step.pixel_color_hex);
                            let px = if step.window_relative && cfg.triggers.window.hwnd != 0 {
                                client_to_screen_pt(
                                    cfg.triggers.window.hwnd,
                                    step.pixel_x,
                                    step.pixel_y,
                                )
                                .unwrap_or((step.pixel_x, step.pixel_y))
                            } else {
                                (step.pixel_x, step.pixel_y)
                            };
                            let timeout = Instant::now()
                                + Duration::from_millis(step.pixel_timeout_ms.max(100));
                            let mut satisfied = false;
                            while Instant::now() < timeout {
                                if self.stop_flag.load(Ordering::Relaxed) {
                                    return;
                                }
                                if self.paused_flag.load(Ordering::Acquire) {
                                    std::thread::sleep(Duration::from_millis(30));
                                    continue;
                                }
                                let cur = read_pixel_rgb(px.0, px.1);
                                let matches =
                                    color_distance(cur, target_rgb) <= step.pixel_tolerance as f64;
                                if (step.pixel_wait_match && matches)
                                    || (!step.pixel_wait_match && !matches)
                                {
                                    satisfied = true;
                                    break;
                                }
                                std::thread::sleep(Duration::from_millis(30));
                            }
                            if !satisfied && step.stop_on_timeout {
                                self.log(
                                    "warn",
                                    format!("WaitPixel timed out on step #{}", orig_i + 1),
                                );
                                return;
                            }
                        }
                    }

                    let delay = sample_range_ms(step.delay_after_ms, step.delay_max_ms);
                    if delay > 0.05 {
                        precise_sleep_us((delay * 1000.0) as u64, &self.stop_flag, spin);
                    }
                }
            }

            if seq.return_cursor {
                move_cursor_instant(orig_cursor.0, orig_cursor.1, seq.backend);
                expected_pos = orig_cursor;
            }
            if seq.loop_delay_ms > 0.05 {
                precise_sleep_us((seq.loop_delay_ms * 1000.0) as u64, &self.stop_flag, spin);
            }
        }
    }

    fn run_macro_loop(&self, cfg: &AppConfig, active_start: Instant) {
        let mac = &cfg.active_macro;
        if mac.events.is_empty() {
            self.log("warn", "Active macro is empty — record or load a macro first");
            *self.status_detail.lock() = "Macro is empty".to_string();
            return;
        }
        let speed = mac.speed.clamp(0.1, 20.0);
        let spin = cfg.prefs.high_precision_spin;
        let mut loop_idx: u64 = 0;

        loop {
            if !self.check_failsafe_and_schedule(cfg) {
                break;
            }
            match mac.repeat_mode {
                RepeatMode::Count if loop_idx >= mac.repeat_count => {
                    *self.status_detail.lock() = format!("Macro finished ({} loops)", loop_idx);
                    break;
                }
                RepeatMode::Duration
                    if active_start.elapsed() >= Duration::from_secs(mac.repeat_duration_sec) =>
                {
                    *self.status_detail.lock() = "Macro duration finished".to_string();
                    break;
                }
                _ => {}
            }

            loop_idx += 1;
            self.current_loop.store(loop_idx, Ordering::Relaxed);
            self.set_state(
                EngineState::Running,
                format!("Playing macro '{}' (loop {})", mac.name, loop_idx),
            );

            for (i, ev) in mac.events.iter().enumerate() {
                if self.stop_flag.load(Ordering::Relaxed) {
                    return;
                }
                while self.paused_flag.load(Ordering::Acquire) {
                    if self.stop_flag.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(30));
                }
                if !self.check_failsafe_and_schedule(cfg) {
                    return;
                }
                self.active_step_index.store(i as i32, Ordering::Relaxed);

                let mut wait_ms = ev.delay_ms / speed;
                if mac.jitter_percent > 0.0 && wait_ms > 1.0 {
                    let frac = mac.jitter_percent.clamp(0.0, 60.0) / 100.0;
                    let j = rand::thread_rng().gen_range(-frac..=frac);
                    wait_ms = (wait_ms * (1.0 + j)).max(0.5);
                }
                if wait_ms > 0.05 {
                    precise_sleep_us((wait_ms * 1000.0) as u64, &self.stop_flag, spin);
                }

                match ev.kind {
                    MacroEventKind::MouseMove => {
                        move_cursor_instant(ev.x, ev.y, InputBackend::SendInput);
                    }
                    MacroEventKind::MouseDown => {
                        move_cursor_instant(ev.x, ev.y, InputBackend::SendInput);
                        if let Some(btn) = ev.button {
                            send_mouse_button(btn, true, InputBackend::SendInput);
                            self.record_click_metric(1);
                        }
                    }
                    MacroEventKind::MouseUp => {
                        move_cursor_instant(ev.x, ev.y, InputBackend::SendInput);
                        if let Some(btn) = ev.button {
                            send_mouse_button(btn, false, InputBackend::SendInput);
                        }
                    }
                    MacroEventKind::Wheel => {
                        send_mouse_wheel(ev.delta, ev.extended, InputBackend::SendInput);
                        self.record_click_metric(1);
                    }
                    MacroEventKind::KeyDown => {
                        send_key_raw(ev.vk, ev.scan, ev.extended, true, InputBackend::SendInput);
                        self.record_click_metric(1);
                    }
                    MacroEventKind::KeyUp => {
                        send_key_raw(ev.vk, ev.scan, ev.extended, false, InputBackend::SendInput);
                    }
                }
            }

            if mac.loop_pause_ms > 0.5 {
                precise_sleep_us(
                    (mac.loop_pause_ms * 1000.0) as u64,
                    &self.stop_flag,
                    spin,
                );
            }
        }
        // Keep post_mouse_move used cleanly in case macro uses PostMessage later
        let _ = post_mouse_move;
    }

    pub fn build_telemetry(&self, cfg: &AppConfig, include_screen_probes: bool) -> TelemetrySnapshot {
        if take_input_blocked_flag() && !self.input_blocked_warning.swap(true, Ordering::AcqRel) {
            self.log(
                "warn",
                "Windows blocked SendInput — target app may be elevated (try Run as Administrator)",
            );
        }

        let (cx, cy) = get_cursor_pos();
        let cursor_hex = if include_screen_probes {
            let (cr, cg, cb) = read_pixel_rgb(cx, cy);
            format_hex_color(cr, cg, cb)
        } else {
            "#000000".to_string()
        };

        let pixel_probe = if include_screen_probes && cfg.triggers.pixel.mode != PixelTriggerMode::Disabled {
            let (pr, pg, pb) = read_pixel_rgb(cfg.triggers.pixel.x, cfg.triggers.pixel.y);
            let target = parse_hex_color(&cfg.triggers.pixel.target_color_hex);
            let dist = color_distance((pr, pg, pb), target);
            Some(PixelProbeResult {
                x: cfg.triggers.pixel.x,
                y: cfg.triggers.pixel.y,
                r: pr,
                g: pg,
                b: pb,
                hex: format_hex_color(pr, pg, pb),
                distance: (dist * 10.0).round() / 10.0,
                matched: dist <= cfg.triggers.pixel.tolerance as f64,
            })
        } else {
            None
        };

        let (_, fg_title) = active_foreground_info();
        let now = Instant::now();
        let live_cps = {
            let mut q = self.click_timestamps.lock();
            while let Some(&front) = q.front() {
                if now.duration_since(front) > Duration::from_secs(1) {
                    q.pop_front();
                } else {
                    break;
                }
            }
            q.len() as f64
        };
        let stats = self.stats.lock().clone();
        let cap_target = hook_state().capture_target.lock().clone();
        let session_clicks = self.session_clicks.load(Ordering::Relaxed);
        let el = if self.running_flag.load(Ordering::Relaxed) {
            self.session_start
                .lock()
                .map(|t| t.elapsed().as_secs_f64())
                .unwrap_or(0.0)
        } else {
            *self.elapsed_sec.lock()
        };
        let avg_cps = if el > 0.05 && session_clicks > 0 {
            ((session_clicks as f64 / el) * 10.0).round() / 10.0
        } else {
            (*self.avg_cps.lock() * 10.0).round() / 10.0
        };

        TelemetrySnapshot {
            state: self.get_state(),
            mode: *self.active_mode.lock(),
            status_detail: self.status_detail.lock().clone(),
            session_clicks,
            current_loop: self.current_loop.load(Ordering::Relaxed),
            active_step_index: self.active_step_index.load(Ordering::Relaxed),
            live_cps,
            avg_cps,
            peak_cps: *self.peak_cps.lock(),
            elapsed_sec: (el * 10.0).round() / 10.0,
            countdown_remaining: *self.countdown_remaining.lock(),
            cursor_x: cx,
            cursor_y: cy,
            cursor_color_hex: cursor_hex,
            idle_seconds: (idle_duration_seconds() * 10.0).round() / 10.0,
            pixel_probe,
            active_window_title: fg_title,
            recorded_events_count: hook_state().recorded_events.lock().len(),
            lifetime_clicks: stats.lifetime_clicks,
            lifetime_sessions: stats.lifetime_sessions,
            lifetime_runtime_sec: (stats.lifetime_runtime_sec * 10.0).round() / 10.0,
            all_time_peak_cps: stats.all_time_peak_cps,
            last_click_interval_ms: *self.last_click_interval_ms.lock(),
            recent_logs: self.logs.lock().iter().cloned().collect(),
            capturing_hotkey: cap_target,
            picking_mode: None,
            input_blocked_warning: self.input_blocked_warning.load(Ordering::Relaxed),
        }
    }
}

pub fn action_overhead_us(click_type: ClickType, hold_ms: f64) -> u64 {
    let h = (hold_ms.max(0.0) * 1000.0) as u64;
    match click_type {
        ClickType::Single => h,
        ClickType::Double => h * 2 + 38_000,
        ClickType::Triple => h * 3 + 76_000,
        ClickType::Hold | ClickType::Release => 0,
        ClickType::ScrollUp
        | ClickType::ScrollDown
        | ClickType::ScrollLeft
        | ClickType::ScrollRight => 0,
    }
}

pub fn time_reached_stop(now: NaiveTime, stop: NaiveTime, start: Option<NaiveTime>) -> bool {
    if let Some(st) = start {
        if st <= stop {
            now >= stop
        } else {
            // Overnight window (e.g., 22:00 -> 06:00)
            now >= stop && now < st
        }
    } else {
        now >= stop
    }
}

fn normalize_hms(raw: &str) -> String {
    let t = raw.trim();
    if t.len() == 5 && t.as_bytes()[2] == b':' {
        format!("{}:00", t)
    } else {
        t.to_string()
    }
}

fn pixel_matches(px: &PixelTriggerConfig) -> bool {
    let cur = read_pixel_rgb(px.x, px.y);
    let target = parse_hex_color(&px.target_color_hex);
    color_distance(cur, target) <= px.tolerance as f64
}

fn resolve_clicker_target(c: &ClickerSettings, triggers: &SmartTriggersConfig) -> (i32, i32) {
    let mut rng = rand::thread_rng();
    let (mut x, mut y) = match c.location_mode {
        LocationMode::CurrentCursor => get_cursor_pos(),
        LocationMode::FixedPoint => {
            if triggers.window.enabled && triggers.window.client_relative && triggers.window.hwnd != 0
            {
                client_to_screen_pt(triggers.window.hwnd, c.fixed_x, c.fixed_y)
                    .unwrap_or((c.fixed_x, c.fixed_y))
            } else {
                (c.fixed_x, c.fixed_y)
            }
        }
        LocationMode::RandomRegion => {
            let w = c.region.width.max(1);
            let h = c.region.height.max(1);
            if c.region_gaussian {
                let cx = c.region.x as f64 + w as f64 / 2.0;
                let cy = c.region.y as f64 + h as f64 / 2.0;
                let sx = (w as f64 / 6.0).max(1.0);
                let sy = (h as f64 / 6.0).max(1.0);
                let gx = (cx + standard_normal() * sx)
                    .clamp(c.region.x as f64, (c.region.x + w - 1) as f64);
                let gy = (cy + standard_normal() * sy)
                    .clamp(c.region.y as f64, (c.region.y + h - 1) as f64);
                (gx.round() as i32, gy.round() as i32)
            } else {
                (
                    rng.gen_range(c.region.x..(c.region.x + w)),
                    rng.gen_range(c.region.y..(c.region.y + h)),
                )
            }
        }
    };
    if c.position_jitter_px > 0 {
        let r = c.position_jitter_px as i32;
        x += rng.gen_range(-r..=r);
        y += rng.gen_range(-r..=r);
    }
    (x, y)
}

pub fn standard_normal() -> f64 {
    let mut rng = rand::thread_rng();
    let u1: f64 = rng.gen_range(1e-7..1.0);
    let u2: f64 = rng.gen_range(0.0..1.0);
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}

pub fn sample_interval_us(c: &ClickerSettings, elapsed_sec: f64) -> u64 {
    let base_us = if c.ramp_enabled {
        let frac = (elapsed_sec / c.ramp_duration_sec.max(0.1)).clamp(0.0, 1.0);
        let cur_cps = (c.ramp_start_cps + (c.ramp_end_cps - c.ramp_start_cps) * frac)
            .clamp(0.05, 10_000.0);
        1_000_000.0 / cur_cps
    } else {
        c.base_interval_us()
    };

    if !c.jitter_enabled {
        return base_us.round().max(100.0) as u64;
    }

    let spread_us = base_us * (c.jitter_percent.clamp(0.0, 90.0) / 100.0)
        + c.jitter_ms.max(0.0) * 1000.0;
    let delta = match c.jitter_distribution {
        JitterDistribution::Uniform => {
            if spread_us > 0.0 {
                rand::thread_rng().gen_range(-spread_us..=spread_us)
            } else {
                0.0
            }
        }
        JitterDistribution::Gaussian => standard_normal() * (spread_us / 2.2),
    };
    let min_us = (c.min_interval_ms.max(0.1) * 1000.0).min(base_us);
    let max_us = (c.max_interval_ms.max(c.min_interval_ms) * 1000.0).max(base_us);
    (base_us + delta).clamp(min_us, max_us).round() as u64
}

fn sample_hold_ms(c: &ClickerSettings) -> f64 {
    if c.hold_jitter_ms <= 0.05 {
        return c.hold_duration_ms.max(0.0);
    }
    let j = rand::thread_rng().gen_range(-c.hold_jitter_ms..=c.hold_jitter_ms);
    (c.hold_duration_ms + j).max(0.0)
}

fn sample_range_ms(min_ms: f64, max_ms: f64) -> f64 {
    if max_ms > min_ms + 0.1 {
        rand::thread_rng().gen_range(min_ms..=max_ms)
    } else {
        min_ms.max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::IntervalMode;

    #[test]
    fn sample_interval_respects_fixed_and_cps() {
        let mut c = ClickerSettings::default();
        c.interval_mode = IntervalMode::Cps;
        c.target_cps = 25.0;
        assert_eq!(sample_interval_us(&c, 0.0), 40_000);

        c.interval_mode = IntervalMode::Fixed;
        c.hours = 0;
        c.minutes = 0;
        c.seconds = 1;
        c.milliseconds = 250;
        c.microseconds = 500;
        assert_eq!(sample_interval_us(&c, 0.0), 1_250_500);
    }

    #[test]
    fn sample_interval_jitter_clamps_within_bounds() {
        let mut c = ClickerSettings::default();
        c.interval_mode = IntervalMode::Cps;
        c.target_cps = 10.0; // 100ms
        c.jitter_enabled = true;
        c.jitter_percent = 50.0;
        c.min_interval_ms = 60.0;
        c.max_interval_ms = 140.0;
        for _ in 0..200 {
            let v = sample_interval_us(&c, 0.0);
            assert!((60_000..=140_000).contains(&v), "got {}", v);
        }
    }

    #[test]
    fn ramp_interpolates_cps_linearly() {
        let mut c = ClickerSettings::default();
        c.ramp_enabled = true;
        c.ramp_start_cps = 2.0; // 500ms
        c.ramp_end_cps = 10.0; // 100ms
        c.ramp_duration_sec = 10.0;
        assert_eq!(sample_interval_us(&c, 0.0), 500_000);
        assert_eq!(sample_interval_us(&c, 5.0), 166_667); // 6 CPS
        assert_eq!(sample_interval_us(&c, 10.0), 100_000);
    }

    #[test]
    fn action_overhead_accounts_for_multi_clicks() {
        assert_eq!(action_overhead_us(ClickType::Single, 15.0), 15_000);
        assert_eq!(action_overhead_us(ClickType::Double, 15.0), 68_000);
        assert_eq!(action_overhead_us(ClickType::Triple, 10.0), 106_000);
        assert_eq!(action_overhead_us(ClickType::ScrollDown, 25.0), 0);
        assert_eq!(action_overhead_us(ClickType::Hold, 25.0), 0);
    }

    #[test]
    fn schedule_stop_handles_normal_and_overnight_windows() {
        let t = |h, m, s| NaiveTime::from_hms_opt(h, m, s).unwrap();
        // Normal 09:00 -> 17:00
        assert!(!time_reached_stop(t(16, 59, 59), t(17, 0, 0), Some(t(9, 0, 0))));
        assert!(time_reached_stop(t(17, 0, 0), t(17, 0, 0), Some(t(9, 0, 0))));
        assert!(time_reached_stop(t(17, 0, 12), t(17, 0, 0), Some(t(9, 0, 0))));
        // Overnight 22:00 -> 06:00
        assert!(!time_reached_stop(t(23, 30, 0), t(6, 0, 0), Some(t(22, 0, 0))));
        assert!(!time_reached_stop(t(5, 59, 59), t(6, 0, 0), Some(t(22, 0, 0))));
        assert!(time_reached_stop(t(6, 0, 5), t(6, 0, 0), Some(t(22, 0, 0))));
    }
}
