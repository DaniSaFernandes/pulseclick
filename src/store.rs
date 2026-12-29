use crate::models::{
    AppConfig, AppMode, ClickType, ClickerSettings, IntervalMode, JitterDistribution,
    LocationMode, MacroData, MouseButtonKind, MovementStyle, ProfileData, RepeatMode,
    SequenceSettings, SequenceStep, SequenceStepKind, SmartTriggersConfig,
};
use std::fs;
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};

const STARTUP_REG_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_VALUE_NAME: &str = "PulseClick";

pub struct Store {
    base_dir: PathBuf,
    profiles_dir: PathBuf,
    macros_dir: PathBuf,
}

impl Store {
    pub fn new() -> Self {
        let base_dir = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("PulseClick");
        let profiles_dir = base_dir.join("profiles");
        let macros_dir = base_dir.join("macros");
        let _ = fs::create_dir_all(&profiles_dir);
        let _ = fs::create_dir_all(&macros_dir);
        Self {
            base_dir,
            profiles_dir,
            macros_dir,
        }
    }

    pub fn config_path(&self) -> PathBuf {
        self.base_dir.join("config.json")
    }

    pub fn load_config(&self) -> AppConfig {
        let path = self.config_path();
        let mut cfg = match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<AppConfig>(&raw).unwrap_or_default(),
            Err(_) => AppConfig::default(),
        };
        cfg.prefs.launch_at_startup = is_startup_enabled();
        cfg
    }

    pub fn save_config(&self, cfg: &AppConfig) -> Result<(), String> {
        let _ = fs::create_dir_all(&self.base_dir);
        let raw = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
        let tmp = self.base_dir.join("config.json.tmp");
        fs::write(&tmp, &raw).map_err(|e| e.to_string())?;
        if fs::rename(&tmp, self.config_path()).is_err() {
            // Fallback direct write if Windows antivirus/indexer briefly locks destination
            fs::write(self.config_path(), &raw).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(&tmp);
        }
        Ok(())
    }

    pub fn list_profiles(&self) -> Vec<ProfileData> {
        let mut list = builtin_profiles();
        if let Ok(entries) = fs::read_dir(&self.profiles_dir) {
            let mut custom = Vec::new();
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|s| s.to_str()) == Some("json") {
                    if let Ok(raw) = fs::read_to_string(&p) {
                        if let Ok(mut prof) = serde_json::from_str::<ProfileData>(&raw) {
                            prof.is_builtin = false;
                            custom.push(prof);
                        }
                    }
                }
            }
            custom.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            list.extend(custom);
        }
        list
    }

    pub fn save_profile(&self, profile: &ProfileData) -> Result<ProfileData, String> {
        let _ = fs::create_dir_all(&self.profiles_dir);
        let mut prof = profile.clone();
        prof.is_builtin = false;
        let safe_id = sanitize_filename(&prof.id);
        let path = self.profiles_dir.join(format!("{}.json", safe_id));
        let raw = serde_json::to_string_pretty(&prof).map_err(|e| e.to_string())?;
        fs::write(path, raw).map_err(|e| e.to_string())?;
        Ok(prof)
    }

    pub fn delete_profile(&self, id: &str) -> Result<(), String> {
        let safe_id = sanitize_filename(id);
        let path = self.profiles_dir.join(format!("{}.json", safe_id));
        if path.exists() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn list_macros(&self) -> Vec<MacroData> {
        let mut list = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.macros_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|s| s.to_str()) == Some("json") {
                    if let Ok(raw) = fs::read_to_string(&p) {
                        if let Ok(m) = serde_json::from_str::<MacroData>(&raw) {
                            list.push(m);
                        }
                    }
                }
            }
        }
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        list
    }

    pub fn save_macro(&self, m: &MacroData) -> Result<(), String> {
        let _ = fs::create_dir_all(&self.macros_dir);
        let safe_id = sanitize_filename(&m.id);
        let path = self.macros_dir.join(format!("{}.json", safe_id));
        let raw = serde_json::to_string_pretty(m).map_err(|e| e.to_string())?;
        fs::write(path, raw).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_macro(&self, id: &str) -> Result<(), String> {
        let safe_id = sanitize_filename(id);
        let path = self.macros_dir.join(format!("{}.json", safe_id));
        if path.exists() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn sanitize_filename(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if cleaned.is_empty() {
        "item".to_string()
    } else {
        cleaned
    }
}

pub fn builtin_profiles() -> Vec<ProfileData> {
    let rapid = ProfileData {
        id: "builtin-rapid-left".to_string(),
        name: "Rapid Left Click".to_string(),
        description: "Crisp 10 CPS left click following cursor".to_string(),
        is_builtin: true,
        mode: AppMode::Clicker,
        clicker: ClickerSettings::default(),
        sequence: SequenceSettings::default(),
        triggers: SmartTriggersConfig::default(),
    };

    let humanized = ProfileData {
        id: "builtin-humanized-gaming".to_string(),
        name: "Humanized Gaming".to_string(),
        description: "13 CPS with Gaussian timing jitter & natural hold times".to_string(),
        is_builtin: true,
        mode: AppMode::Clicker,
        clicker: ClickerSettings {
            interval_mode: IntervalMode::Cps,
            target_cps: 13.0,
            jitter_enabled: true,
            jitter_distribution: JitterDistribution::Gaussian,
            jitter_percent: 22.0,
            min_interval_ms: 48.0,
            max_interval_ms: 140.0,
            hold_duration_ms: 28.0,
            hold_jitter_ms: 12.0,
            position_jitter_px: 2,
            ..ClickerSettings::default()
        },
        sequence: SequenceSettings::default(),
        triggers: SmartTriggersConfig::default(),
    };

    let double_click = ProfileData {
        id: "builtin-double-click".to_string(),
        name: "Double-Click Automator".to_string(),
        description: "Periodic double-click every 500 ms".to_string(),
        is_builtin: true,
        mode: AppMode::Clicker,
        clicker: ClickerSettings {
            interval_mode: IntervalMode::Fixed,
            seconds: 0,
            milliseconds: 500,
            click_type: ClickType::Double,
            hold_duration_ms: 15.0,
            ..ClickerSettings::default()
        },
        sequence: SequenceSettings::default(),
        triggers: SmartTriggersConfig::default(),
    };

    let burst = ProfileData {
        id: "builtin-burst-fire".to_string(),
        name: "Burst Fire (5-Shot)".to_string(),
        description: "5 rapid clicks at 20 CPS with 600 ms cooldown".to_string(),
        is_builtin: true,
        mode: AppMode::Clicker,
        clicker: ClickerSettings {
            interval_mode: IntervalMode::Cps,
            target_cps: 20.0,
            burst_enabled: true,
            burst_count: 5,
            burst_cooldown_ms: 600.0,
            ..ClickerSettings::default()
        },
        sequence: SequenceSettings::default(),
        triggers: SmartTriggersConfig::default(),
    };

    let anti_afk = ProfileData {
        id: "builtin-anti-afk".to_string(),
        name: "Anti-AFK Gentle Scroll".to_string(),
        description: "Gentle 1-notch scroll pulse every 45 seconds when idle".to_string(),
        is_builtin: true,
        mode: AppMode::Clicker,
        clicker: ClickerSettings {
            interval_mode: IntervalMode::Fixed,
            seconds: 45,
            milliseconds: 0,
            button: MouseButtonKind::Middle,
            click_type: ClickType::ScrollDown,
            scroll_notches: 1,
            jitter_enabled: true,
            jitter_distribution: JitterDistribution::Uniform,
            jitter_percent: 10.0,
            min_interval_ms: 30_000.0,
            max_interval_ms: 60_000.0,
            ..ClickerSettings::default()
        },
        sequence: SequenceSettings::default(),
        triggers: SmartTriggersConfig {
            auto_pause_on_mouse_move: true,
            mouse_move_threshold_px: 24,
            mouse_move_resume_sec: 5.0,
            ..SmartTriggersConfig::default()
        },
    };

    let seq_demo = ProfileData {
        id: "builtin-sequence-demo".to_string(),
        name: "Multi-Point Workflow Demo".to_string(),
        description: "Sample 3-step Bézier click sequence ready to customize".to_string(),
        is_builtin: true,
        mode: AppMode::Sequence,
        clicker: ClickerSettings::default(),
        sequence: SequenceSettings {
            repeat_mode: RepeatMode::Count,
            repeat_count: 3,
            loop_delay_ms: 500.0,
            return_cursor: true,
            steps: vec![
                SequenceStep {
                    id: "demo-step-1".to_string(),
                    label: "Open Panel".to_string(),
                    kind: SequenceStepKind::Click,
                    x: 420,
                    y: 300,
                    movement_style: MovementStyle::Bezier,
                    move_duration_ms: 180,
                    delay_after_ms: 300.0,
                    delay_max_ms: 350.0,
                    ..SequenceStep::default()
                },
                SequenceStep {
                    id: "demo-step-2".to_string(),
                    label: "Confirm Action".to_string(),
                    kind: SequenceStepKind::Click,
                    x: 720,
                    y: 420,
                    movement_style: MovementStyle::Bezier,
                    move_duration_ms: 180,
                    delay_after_ms: 250.0,
                    delay_max_ms: 300.0,
                    ..SequenceStep::default()
                },
                SequenceStep {
                    id: "demo-step-3".to_string(),
                    label: "Scroll List".to_string(),
                    kind: SequenceStepKind::Scroll,
                    click_type: ClickType::ScrollDown,
                    x: 720,
                    y: 420,
                    scroll_notches: 3,
                    delay_after_ms: 400.0,
                    delay_max_ms: 400.0,
                    ..SequenceStep::default()
                },
            ],
            ..SequenceSettings::default()
        },
        triggers: SmartTriggersConfig {
            window: Default::default(),
            pixel: Default::default(),
            ..SmartTriggersConfig::default()
        },
    };

    let _ = LocationMode::CurrentCursor;
    vec![rapid, humanized, double_click, burst, anti_afk, seq_demo]
}

pub fn set_startup_enabled(enable: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_cmd = format!("\"{}\" --minimized", exe.display());
    unsafe {
        let path_w = crate::win_util::to_wide_null(STARTUP_REG_PATH);
        let name_w = crate::win_util::to_wide_null(STARTUP_VALUE_NAME);
        let mut hkey = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path_w.as_ptr()),
            Some(0),
            KEY_WRITE,
            &mut hkey,
        );
        if status.is_err() {
            return Err("Could not open HKCU Run registry key".to_string());
        }
        let res = if enable {
            let val_w = crate::win_util::to_wide_null(&exe_cmd);
            let bytes = std::slice::from_raw_parts(
                val_w.as_ptr() as *const u8,
                val_w.len() * std::mem::size_of::<u16>(),
            );
            RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), Some(0), REG_SZ, Some(bytes))
        } else {
            let r = RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr()));
            if r.is_err() {
                // ignore if already absent
                windows::Win32::Foundation::ERROR_SUCCESS
            } else {
                r
            }
        };
        let _ = RegCloseKey(hkey);
        if res.is_err() {
            return Err("Failed updating startup registry value".to_string());
        }
    }
    Ok(())
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let path_w = crate::win_util::to_wide_null(STARTUP_REG_PATH);
        let name_w = crate::win_util::to_wide_null(STARTUP_VALUE_NAME);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path_w.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut data_len: u32 = 0;
        let exists = RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            None,
            None,
            Some(&mut data_len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}
