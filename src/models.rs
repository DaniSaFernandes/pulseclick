use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiMode {
    Simple,
    Advanced,
}

impl Default for UiMode {
    fn default() -> Self {
        Self::Simple
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppMode {
    Clicker,
    Sequence,
    Macro,
}

impl Default for AppMode {
    fn default() -> Self {
        Self::Clicker
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineState {
    Idle,
    Countdown,
    WaitingTrigger,
    Running,
    Paused,
    Recording,
}

impl Default for EngineState {
    fn default() -> Self {
        Self::Idle
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButtonKind {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

impl Default for MouseButtonKind {
    fn default() -> Self {
        Self::Left
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickType {
    Single,
    Double,
    Triple,
    Hold,
    Release,
    ScrollUp,
    ScrollDown,
    ScrollLeft,
    ScrollRight,
}

impl Default for ClickType {
    fn default() -> Self {
        Self::Single
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntervalMode {
    Fixed,
    Cps,
}

impl Default for IntervalMode {
    fn default() -> Self {
        Self::Cps
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JitterDistribution {
    Uniform,
    Gaussian,
}

impl Default for JitterDistribution {
    fn default() -> Self {
        Self::Uniform
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocationMode {
    CurrentCursor,
    FixedPoint,
    RandomRegion,
}

impl Default for LocationMode {
    fn default() -> Self {
        Self::CurrentCursor
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MovementStyle {
    Instant,
    Linear,
    Bezier,
}

impl Default for MovementStyle {
    fn default() -> Self {
        Self::Instant
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputBackend {
    SendInput,
    LegacyEvent,
    PostMessage,
}

impl Default for InputBackend {
    fn default() -> Self {
        Self::SendInput
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    Infinite,
    Count,
    Duration,
}

impl Default for RepeatMode {
    fn default() -> Self {
        Self::Infinite
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PixelTriggerMode {
    Disabled,
    ClickWhileMatch,
    ClickWhileMismatch,
    WaitUntilMatchThenStart,
    WaitUntilChangeThenStart,
    StopOnMatch,
    StopOnMismatch,
}

impl Default for PixelTriggerMode {
    fn default() -> Self {
        Self::Disabled
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyActivation {
    Toggle,
    Hold,
}

impl Default for HotkeyActivation {
    fn default() -> Self {
        Self::Toggle
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeAccent {
    Emerald,
    Cyan,
    Violet,
    Amber,
    Rose,
}

impl Default for ThemeAccent {
    fn default() -> Self {
        Self::Emerald
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeSurface {
    Obsidian,
    Midnight,
    Slate,
}

impl Default for ThemeSurface {
    fn default() -> Self {
        Self::Obsidian
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModifierFlags {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

impl Default for ModifierFlags {
    fn default() -> Self {
        Self {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RegionRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Default for RegionRect {
    fn default() -> Self {
        Self {
            x: 200,
            y: 200,
            width: 300,
            height: 200,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ClickerSettings {
    pub interval_mode: IntervalMode,
    pub target_cps: f64,
    pub hours: u32,
    pub minutes: u32,
    pub seconds: u32,
    pub milliseconds: u32,
    pub microseconds: u32,

    pub jitter_enabled: bool,
    pub jitter_distribution: JitterDistribution,
    pub jitter_percent: f64,
    pub jitter_ms: f64,
    pub min_interval_ms: f64,
    pub max_interval_ms: f64,

    pub button: MouseButtonKind,
    pub click_type: ClickType,
    pub scroll_notches: i32,
    pub hold_duration_ms: f64,
    pub hold_jitter_ms: f64,
    pub modifiers: ModifierFlags,

    pub burst_enabled: bool,
    pub burst_count: u32,
    pub burst_cooldown_ms: f64,

    pub ramp_enabled: bool,
    pub ramp_start_cps: f64,
    pub ramp_end_cps: f64,
    pub ramp_duration_sec: f64,

    pub repeat_mode: RepeatMode,
    pub repeat_count: u64,
    pub repeat_duration_sec: u64,
    pub start_delay_sec: f64,

    pub location_mode: LocationMode,
    pub fixed_x: i32,
    pub fixed_y: i32,
    pub region: RegionRect,
    pub region_gaussian: bool,
    pub position_jitter_px: u32,
    pub movement_style: MovementStyle,
    pub move_duration_ms: u32,
    pub return_cursor: bool,
    pub backend: InputBackend,
}

impl Default for ClickerSettings {
    fn default() -> Self {
        Self {
            interval_mode: IntervalMode::Cps,
            target_cps: 10.0,
            hours: 0,
            minutes: 0,
            seconds: 0,
            milliseconds: 100,
            microseconds: 0,
            jitter_enabled: false,
            jitter_distribution: JitterDistribution::Gaussian,
            jitter_percent: 15.0,
            jitter_ms: 0.0,
            min_interval_ms: 10.0,
            max_interval_ms: 5000.0,
            button: MouseButtonKind::Left,
            click_type: ClickType::Single,
            scroll_notches: 3,
            hold_duration_ms: 12.0,
            hold_jitter_ms: 0.0,
            modifiers: ModifierFlags::default(),
            burst_enabled: false,
            burst_count: 5,
            burst_cooldown_ms: 500.0,
            ramp_enabled: false,
            ramp_start_cps: 2.0,
            ramp_end_cps: 15.0,
            ramp_duration_sec: 10.0,
            repeat_mode: RepeatMode::Infinite,
            repeat_count: 100,
            repeat_duration_sec: 60,
            start_delay_sec: 0.0,
            location_mode: LocationMode::CurrentCursor,
            fixed_x: 960,
            fixed_y: 540,
            region: RegionRect::default(),
            region_gaussian: false,
            position_jitter_px: 0,
            movement_style: MovementStyle::Instant,
            move_duration_ms: 120,
            return_cursor: false,
            backend: InputBackend::SendInput,
        }
    }
}

impl ClickerSettings {
    pub fn base_interval_us(&self) -> f64 {
        match self.interval_mode {
            IntervalMode::Cps => {
                let cps = self.target_cps.clamp(0.01, 10_000.0);
                1_000_000.0 / cps
            }
            IntervalMode::Fixed => {
                let total = (self.hours as f64) * 3_600_000_000.0
                    + (self.minutes as f64) * 60_000_000.0
                    + (self.seconds as f64) * 1_000_000.0
                    + (self.milliseconds as f64) * 1_000.0
                    + (self.microseconds as f64);
                total.max(100.0)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SequenceStepKind {
    Click,
    Move,
    Drag,
    Scroll,
    Wait,
    KeyPress,
    TypeText,
    WaitPixel,
}

impl Default for SequenceStepKind {
    fn default() -> Self {
        Self::Click
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SequenceStep {
    pub id: String,
    pub enabled: bool,
    pub label: String,
    pub kind: SequenceStepKind,
    pub button: MouseButtonKind,
    pub click_type: ClickType,
    pub use_current_cursor: bool,
    pub x: i32,
    pub y: i32,
    pub end_x: i32,
    pub end_y: i32,
    pub window_relative: bool,
    pub position_jitter_px: u32,
    pub movement_style: MovementStyle,
    pub move_duration_ms: u32,
    pub scroll_notches: i32,
    pub hold_duration_ms: f64,
    pub delay_after_ms: f64,
    pub delay_max_ms: f64, // when > delay_after_ms, uniform random delay between min..max
    pub repeat: u32,
    pub modifiers: ModifierFlags,
    pub key_vk: u32,
    pub key_name: String,
    pub text: String,
    pub pixel_x: i32,
    pub pixel_y: i32,
    pub pixel_color_hex: String,
    pub pixel_tolerance: u8,
    pub pixel_wait_match: bool,
    pub pixel_timeout_ms: u64,
    pub stop_on_timeout: bool,
}

impl Default for SequenceStep {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            enabled: true,
            label: "Click Step".to_string(),
            kind: SequenceStepKind::Click,
            button: MouseButtonKind::Left,
            click_type: ClickType::Single,
            use_current_cursor: false,
            x: 640,
            y: 360,
            end_x: 900,
            end_y: 360,
            window_relative: false,
            position_jitter_px: 0,
            movement_style: MovementStyle::Bezier,
            move_duration_ms: 140,
            scroll_notches: 3,
            hold_duration_ms: 18.0,
            delay_after_ms: 250.0,
            delay_max_ms: 250.0,
            repeat: 1,
            modifiers: ModifierFlags::default(),
            key_vk: 0,
            key_name: String::new(),
            text: String::new(),
            pixel_x: 640,
            pixel_y: 360,
            pixel_color_hex: "#00FF88".to_string(),
            pixel_tolerance: 18,
            pixel_wait_match: true,
            pixel_timeout_ms: 10_000,
            stop_on_timeout: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SequenceSettings {
    pub steps: Vec<SequenceStep>,
    pub repeat_mode: RepeatMode,
    pub repeat_count: u64,
    pub repeat_duration_sec: u64,
    pub loop_delay_ms: f64,
    pub start_delay_sec: f64,
    pub return_cursor: bool,
    pub backend: InputBackend,
}

impl Default for SequenceSettings {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            repeat_mode: RepeatMode::Count,
            repeat_count: 1,
            repeat_duration_sec: 60,
            loop_delay_ms: 300.0,
            start_delay_sec: 0.0,
            return_cursor: false,
            backend: InputBackend::SendInput,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MacroEventKind {
    MouseMove,
    MouseDown,
    MouseUp,
    Wheel,
    KeyDown,
    KeyUp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacroEvent {
    pub id: String,
    pub delay_ms: f64,
    pub kind: MacroEventKind,
    pub x: i32,
    pub y: i32,
    pub button: Option<MouseButtonKind>,
    pub delta: i32,
    pub vk: u32,
    pub scan: u32,
    pub extended: bool,
    pub key_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MacroRecordOptions {
    pub record_mouse_clicks: bool,
    pub record_mouse_wheel: bool,
    pub record_mouse_moves: bool,
    pub record_keyboard: bool,
    pub move_min_distance_px: u32,
    pub move_min_interval_ms: u32,
}

impl Default for MacroRecordOptions {
    fn default() -> Self {
        Self {
            record_mouse_clicks: true,
            record_mouse_wheel: true,
            record_mouse_moves: false,
            record_keyboard: true,
            move_min_distance_px: 12,
            move_min_interval_ms: 25,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MacroData {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub events: Vec<MacroEvent>,
    pub speed: f64,
    pub repeat_mode: RepeatMode,
    pub repeat_count: u64,
    pub repeat_duration_sec: u64,
    pub loop_pause_ms: f64,
    pub jitter_percent: f64,
    pub start_delay_sec: f64,
}

impl Default for MacroData {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: "Untitled Macro".to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            events: Vec::new(),
            speed: 1.0,
            repeat_mode: RepeatMode::Count,
            repeat_count: 1,
            repeat_duration_sec: 60,
            loop_pause_ms: 200.0,
            jitter_percent: 0.0,
            start_delay_sec: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowTargetConfig {
    pub enabled: bool,
    pub hwnd: u64,
    pub title: String,
    pub process_name: String,
    pub title_filter: String,
    pub client_relative: bool,
    pub pause_when_unfocused: bool,
    pub stop_when_closed: bool,
}

impl Default for WindowTargetConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hwnd: 0,
            title: String::new(),
            process_name: String::new(),
            title_filter: String::new(),
            client_relative: false,
            pause_when_unfocused: true,
            stop_when_closed: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PixelTriggerConfig {
    pub mode: PixelTriggerMode,
    pub x: i32,
    pub y: i32,
    pub target_color_hex: String,
    pub tolerance: u8,
    pub poll_interval_ms: u32,
    pub click_at_trigger_pos: bool,
}

impl Default for PixelTriggerConfig {
    fn default() -> Self {
        Self {
            mode: PixelTriggerMode::Disabled,
            x: 960,
            y: 540,
            target_color_hex: "#00FF88".to_string(),
            tolerance: 18,
            poll_interval_ms: 40,
            click_at_trigger_pos: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SmartTriggersConfig {
    pub window: WindowTargetConfig,
    pub pixel: PixelTriggerConfig,
    pub idle_start_enabled: bool,
    pub idle_start_seconds: u32,
    pub auto_pause_on_mouse_move: bool,
    pub mouse_move_threshold_px: u32,
    pub mouse_move_resume_sec: f64,
    pub schedule_enabled: bool,
    pub schedule_start_time: String, // "HH:MM:SS" local
    pub schedule_stop_enabled: bool,
    pub schedule_stop_time: String, // "HH:MM:SS" local
}

impl Default for SmartTriggersConfig {
    fn default() -> Self {
        Self {
            window: WindowTargetConfig::default(),
            pixel: PixelTriggerConfig::default(),
            idle_start_enabled: false,
            idle_start_seconds: 60,
            auto_pause_on_mouse_move: false,
            mouse_move_threshold_px: 28,
            mouse_move_resume_sec: 2.0,
            schedule_enabled: false,
            schedule_start_time: "09:00:00".to_string(),
            schedule_stop_enabled: false,
            schedule_stop_time: "17:00:00".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingKind {
    Key,
    Mouse,
}

impl Default for BindingKind {
    fn default() -> Self {
        Self::Key
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyBinding {
    pub kind: BindingKind,
    pub code: u32, // VK code for key, or mouse button ID (1=Left,2=Right,3=Middle,4=X1,5=X2)
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub display: String,
}

impl Default for HotkeyBinding {
    fn default() -> Self {
        Self {
            kind: BindingKind::Key,
            code: 0x75, // F6
            ctrl: false,
            alt: false,
            shift: false,
            display: "F6".to_string(),
        }
    }
}

impl HotkeyBinding {
    pub fn key(vk: u32, ctrl: bool, alt: bool, shift: bool, display: &str) -> Self {
        Self {
            kind: BindingKind::Key,
            code: vk,
            ctrl,
            alt,
            shift,
            display: display.to_string(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.code == 0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub activation_mode: HotkeyActivation,
    pub toggle_start_stop: HotkeyBinding,
    pub pause_resume: HotkeyBinding,
    pub panic_stop: HotkeyBinding,
    pub record_macro: HotkeyBinding,
    pub play_macro: HotkeyBinding,
    pub pick_position: HotkeyBinding,
    pub toggle_hud: HotkeyBinding,
    pub suppress_hotkey_key: bool,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            activation_mode: HotkeyActivation::Toggle,
            toggle_start_stop: HotkeyBinding::key(0x75, false, false, false, "F6"),
            pause_resume: HotkeyBinding::key(0x76, false, false, false, "F7"),
            panic_stop: HotkeyBinding::key(0x77, false, false, false, "F8"),
            record_macro: HotkeyBinding::key(0x78, false, false, false, "F9"),
            play_macro: HotkeyBinding::key(0x79, false, false, false, "F10"),
            pick_position: HotkeyBinding::key(0x7A, false, false, false, "F11"),
            toggle_hud: HotkeyBinding::key(0x4D, true, false, true, "Ctrl+Shift+M"),
            suppress_hotkey_key: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppPreferences {
    pub accent: ThemeAccent,
    pub surface: ThemeSurface,
    pub always_on_top: bool,
    pub minimize_to_tray_on_close: bool,
    pub start_minimized: bool,
    pub launch_at_startup: bool,
    pub show_mini_hud: bool,
    pub show_pin_overlay: bool,
    pub sound_cues: bool,
    pub high_precision_spin: bool,
    pub failsafe_corner: bool,
    pub anti_self_click: bool,
    pub hud_x: i32,
    pub hud_y: i32,
    pub language: String,
    pub ui_mode: UiMode,
    pub adv_width: u32,
    pub adv_height: u32,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            accent: ThemeAccent::Emerald,
            surface: ThemeSurface::Obsidian,
            always_on_top: false,
            minimize_to_tray_on_close: false,
            start_minimized: false,
            launch_at_startup: false,
            show_mini_hud: false,
            show_pin_overlay: false,
            sound_cues: true,
            high_precision_spin: true,
            failsafe_corner: false,
            anti_self_click: true,
            hud_x: 24,
            hud_y: 24,
            language: "auto".to_string(),
            ui_mode: UiMode::Simple,
            adv_width: 1220,
            adv_height: 810,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileData {
    pub id: String,
    pub name: String,
    pub description: String,
    pub is_builtin: bool,
    pub mode: AppMode,
    pub clicker: ClickerSettings,
    pub sequence: SequenceSettings,
    pub triggers: SmartTriggersConfig,
}

impl Default for ProfileData {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: "Rapid Left Click".to_string(),
            description: "Clean 10 CPS left click at cursor".to_string(),
            is_builtin: false,
            mode: AppMode::Clicker,
            clicker: ClickerSettings::default(),
            sequence: SequenceSettings::default(),
            triggers: SmartTriggersConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistentStats {
    pub lifetime_clicks: u64,
    pub lifetime_sessions: u64,
    pub lifetime_runtime_sec: f64,
    pub all_time_peak_cps: f64,
}

impl Default for PersistentStats {
    fn default() -> Self {
        Self {
            lifetime_clicks: 0,
            lifetime_sessions: 0,
            lifetime_runtime_sec: 0.0,
            all_time_peak_cps: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub version: u32,
    pub active_profile_id: String,
    pub mode: AppMode,
    pub clicker: ClickerSettings,
    pub sequence: SequenceSettings,
    pub triggers: SmartTriggersConfig,
    pub hotkeys: HotkeyConfig,
    pub macro_options: MacroRecordOptions,
    pub active_macro: MacroData,
    pub prefs: AppPreferences,
    pub stats: PersistentStats,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: 1,
            active_profile_id: "builtin-rapid-left".to_string(),
            mode: AppMode::Clicker,
            clicker: ClickerSettings::default(),
            sequence: SequenceSettings::default(),
            triggers: SmartTriggersConfig::default(),
            hotkeys: HotkeyConfig::default(),
            macro_options: MacroRecordOptions::default(),
            active_macro: MacroData::default(),
            prefs: AppPreferences::default(),
            stats: PersistentStats::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: u64,
    pub title: String,
    pub process_name: String,
    pub pid: u32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub client_x: i32,
    pub client_y: i32,
    pub client_w: i32,
    pub client_h: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub ts: String,
    pub level: String, // info | warn | error | ok
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PixelProbeResult {
    pub x: i32,
    pub y: i32,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub hex: String,
    pub distance: f64,
    pub matched: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub state: EngineState,
    pub mode: AppMode,
    pub status_detail: String,
    pub session_clicks: u64,
    pub current_loop: u64,
    pub active_step_index: i32,
    pub live_cps: f64,
    pub avg_cps: f64,
    pub peak_cps: f64,
    pub elapsed_sec: f64,
    pub countdown_remaining: f64,
    pub cursor_x: i32,
    pub cursor_y: i32,
    pub cursor_color_hex: String,
    pub idle_seconds: f64,
    pub pixel_probe: Option<PixelProbeResult>,
    pub active_window_title: String,
    pub recorded_events_count: usize,
    pub lifetime_clicks: u64,
    pub lifetime_sessions: u64,
    pub lifetime_runtime_sec: f64,
    pub all_time_peak_cps: f64,
    pub last_click_interval_ms: f64,
    pub recent_logs: Vec<LogEntry>,
    pub capturing_hotkey: Option<String>,
    pub picking_mode: Option<String>,
    pub input_blocked_warning: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PickerResult {
    pub purpose: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub rel_x: i32,
    pub rel_y: i32,
    pub color_hex: String,
    pub hwnd: u64,
    pub window_title: String,
    pub process_name: String,
}
