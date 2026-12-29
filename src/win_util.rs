use crate::models::HotkeyBinding;
use windows::core::BOOL;
use windows::Win32::Foundation::HWND;
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::System::Diagnostics::Debug::Beep;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, MAPVK_VK_TO_VSC, VK_ADD, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE,
    VK_DECIMAL, VK_DIVIDE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_F12, VK_F13,
    VK_F14, VK_F15, VK_F16, VK_F17, VK_F18, VK_F19, VK_F2, VK_F20, VK_F21, VK_F22, VK_F23,
    VK_F24, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_HOME, VK_INSERT, VK_LCONTROL,
    VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_MULTIPLY, VK_NEXT, VK_NUMLOCK, VK_NUMPAD0,
    VK_NUMPAD1, VK_NUMPAD2, VK_NUMPAD3, VK_NUMPAD4, VK_NUMPAD5, VK_NUMPAD6, VK_NUMPAD7, VK_NUMPAD8,
    VK_NUMPAD9, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA,
    VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PAUSE, VK_PRIOR, VK_RCONTROL, VK_RETURN, VK_RIGHT,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SCROLL, VK_SHIFT, VK_SNAPSHOT, VK_SPACE, VK_SUBTRACT, VK_TAB,
    VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

pub fn enable_per_monitor_dpi() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn set_dark_titlebar(hwnd: HWND, dark: bool) {
    unsafe {
        let value: BOOL = BOOL::from(dark);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &value as *const _ as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );
    }
}

pub fn map_locale_to_lang(locale: &str) -> &'static str {
    let lower = locale.trim().to_ascii_lowercase();
    let prefix = lower.split(['-', '_']).next().unwrap_or("");
    match prefix {
        "pt" => "pt",
        "es" => "es",
        "fr" => "fr",
        "de" => "de",
        "it" => "it",
        "nl" => "nl",
        "pl" => "pl",
        "ru" => "ru",
        "ja" => "ja",
        "zh" => "zh",
        _ => "en",
    }
}

pub fn detect_system_language() -> String {
    let mut buf = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(&mut buf) };
    if len > 1 {
        let s = String::from_utf16_lossy(&buf[..(len - 1) as usize]);
        map_locale_to_lang(&s).to_string()
    } else {
        "en".to_string()
    }
}

pub fn resolve_language(pref: &str) -> String {
    let p = pref.trim().to_ascii_lowercase();
    if p.is_empty() || p == "auto" {
        detect_system_language()
    } else {
        map_locale_to_lang(&p).to_string()
    }
}

pub fn virtual_screen_bounds() -> (i32, i32, i32, i32) {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
        (x, y, w, h)
    }
}

pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn parse_hex_color(hex: &str) -> (u8, u8, u8) {
    let cleaned = hex.trim().trim_start_matches('#');
    if cleaned.len() == 6 {
        let r = u8::from_str_radix(&cleaned[0..2], 16).unwrap_or(0);
        let g = u8::from_str_radix(&cleaned[2..4], 16).unwrap_or(0);
        let b = u8::from_str_radix(&cleaned[4..6], 16).unwrap_or(0);
        (r, g, b)
    } else if cleaned.len() == 3 {
        let r = u8::from_str_radix(&cleaned[0..1], 16).unwrap_or(0) * 17;
        let g = u8::from_str_radix(&cleaned[1..2], 16).unwrap_or(0) * 17;
        let b = u8::from_str_radix(&cleaned[2..3], 16).unwrap_or(0) * 17;
        (r, g, b)
    } else {
        (0, 255, 136)
    }
}

pub fn format_hex_color(r: u8, g: u8, b: u8) -> String {
    format!("#{:02X}{:02X}{:02X}", r, g, b)
}

pub fn color_distance(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let dr = a.0 as f64 - b.0 as f64;
    let dg = a.1 as f64 - b.1 as f64;
    let db = a.2 as f64 - b.2 as f64;
    (dr * dr + dg * dg + db * db).sqrt()
}

pub fn play_cue(kind: &str) {
    let (freq, dur) = match kind {
        "start" => (880, 65),
        "stop" => (520, 75),
        "pause" => (660, 55),
        "panic" => (320, 140),
        "record" => (1040, 80),
        "pick" => (1200, 45),
        _ => return,
    };
    std::thread::spawn(move || unsafe {
        let _ = Beep(freq, dur);
    });
}

pub fn is_extended_vk(vk: u32) -> bool {
    matches!(
        vk as u16,
        x if x == VK_INSERT.0
            || x == VK_DELETE.0
            || x == VK_HOME.0
            || x == VK_END.0
            || x == VK_PRIOR.0
            || x == VK_NEXT.0
            || x == VK_LEFT.0
            || x == VK_RIGHT.0
            || x == VK_UP.0
            || x == VK_DOWN.0
            || x == VK_NUMLOCK.0
            || x == VK_RCONTROL.0
            || x == VK_RMENU.0
            || x == VK_LWIN.0
            || x == VK_RWIN.0
            || x == VK_DIVIDE.0
            || x == VK_SNAPSHOT.0
    )
}

pub fn is_modifier_vk(vk: u32) -> bool {
    matches!(
        vk as u16,
        x if x == VK_SHIFT.0
            || x == VK_LSHIFT.0
            || x == VK_RSHIFT.0
            || x == VK_CONTROL.0
            || x == VK_LCONTROL.0
            || x == VK_RCONTROL.0
            || x == VK_MENU.0
            || x == VK_LMENU.0
            || x == VK_RMENU.0
            || x == VK_LWIN.0
            || x == VK_RWIN.0
    )
}

pub fn vk_to_scan(vk: u32) -> u32 {
    unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC) }
}

pub fn vk_name(vk: u32) -> String {
    let v = vk as u16;
    let named = match v {
        x if x == VK_F1.0 => "F1",
        x if x == VK_F2.0 => "F2",
        x if x == VK_F3.0 => "F3",
        x if x == VK_F4.0 => "F4",
        x if x == VK_F5.0 => "F5",
        x if x == VK_F6.0 => "F6",
        x if x == VK_F7.0 => "F7",
        x if x == VK_F8.0 => "F8",
        x if x == VK_F9.0 => "F9",
        x if x == VK_F10.0 => "F10",
        x if x == VK_F11.0 => "F11",
        x if x == VK_F12.0 => "F12",
        x if x == VK_F13.0 => "F13",
        x if x == VK_F14.0 => "F14",
        x if x == VK_F15.0 => "F15",
        x if x == VK_F16.0 => "F16",
        x if x == VK_F17.0 => "F17",
        x if x == VK_F18.0 => "F18",
        x if x == VK_F19.0 => "F19",
        x if x == VK_F20.0 => "F20",
        x if x == VK_F21.0 => "F21",
        x if x == VK_F22.0 => "F22",
        x if x == VK_F23.0 => "F23",
        x if x == VK_F24.0 => "F24",
        x if x == VK_SPACE.0 => "Space",
        x if x == VK_RETURN.0 => "Enter",
        x if x == VK_ESCAPE.0 => "Esc",
        x if x == VK_TAB.0 => "Tab",
        x if x == VK_BACK.0 => "Backspace",
        x if x == VK_INSERT.0 => "Insert",
        x if x == VK_DELETE.0 => "Delete",
        x if x == VK_HOME.0 => "Home",
        x if x == VK_END.0 => "End",
        x if x == VK_PRIOR.0 => "PageUp",
        x if x == VK_NEXT.0 => "PageDown",
        x if x == VK_UP.0 => "Up",
        x if x == VK_DOWN.0 => "Down",
        x if x == VK_LEFT.0 => "Left",
        x if x == VK_RIGHT.0 => "Right",
        x if x == VK_CAPITAL.0 => "CapsLock",
        x if x == VK_NUMLOCK.0 => "NumLock",
        x if x == VK_SCROLL.0 => "ScrollLock",
        x if x == VK_SNAPSHOT.0 => "PrintScreen",
        x if x == VK_PAUSE.0 => "Pause",
        x if x == VK_NUMPAD0.0 => "Num0",
        x if x == VK_NUMPAD1.0 => "Num1",
        x if x == VK_NUMPAD2.0 => "Num2",
        x if x == VK_NUMPAD3.0 => "Num3",
        x if x == VK_NUMPAD4.0 => "Num4",
        x if x == VK_NUMPAD5.0 => "Num5",
        x if x == VK_NUMPAD6.0 => "Num6",
        x if x == VK_NUMPAD7.0 => "Num7",
        x if x == VK_NUMPAD8.0 => "Num8",
        x if x == VK_NUMPAD9.0 => "Num9",
        x if x == VK_MULTIPLY.0 => "Num*",
        x if x == VK_ADD.0 => "Num+",
        x if x == VK_SUBTRACT.0 => "Num-",
        x if x == VK_DECIMAL.0 => "Num.",
        x if x == VK_DIVIDE.0 => "Num/",
        x if x == VK_OEM_1.0 => ";",
        x if x == VK_OEM_PLUS.0 => "=",
        x if x == VK_OEM_COMMA.0 => ",",
        x if x == VK_OEM_MINUS.0 => "-",
        x if x == VK_OEM_PERIOD.0 => ".",
        x if x == VK_OEM_2.0 => "/",
        x if x == VK_OEM_3.0 => "`",
        x if x == VK_OEM_4.0 => "[",
        x if x == VK_OEM_5.0 => "\\",
        x if x == VK_OEM_6.0 => "]",
        x if x == VK_OEM_7.0 => "'",
        x if x == VK_LSHIFT.0 || x == VK_RSHIFT.0 || x == VK_SHIFT.0 => "Shift",
        x if x == VK_LCONTROL.0 || x == VK_RCONTROL.0 || x == VK_CONTROL.0 => "Ctrl",
        x if x == VK_LMENU.0 || x == VK_RMENU.0 || x == VK_MENU.0 => "Alt",
        x if x == VK_LWIN.0 || x == VK_RWIN.0 => "Win",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_string();
    }
    if (0x30..=0x39).contains(&vk) || (0x41..=0x5A).contains(&vk) {
        return (vk as u8 as char).to_string();
    }
    format!("VK_{:02X}", vk)
}

pub fn format_hotkey_display(binding: &HotkeyBinding) -> String {
    let mut parts = Vec::new();
    if binding.ctrl {
        parts.push("Ctrl".to_string());
    }
    if binding.alt {
        parts.push("Alt".to_string());
    }
    if binding.shift {
        parts.push("Shift".to_string());
    }
    match binding.kind {
        crate::models::BindingKind::Key => parts.push(vk_name(binding.code)),
        crate::models::BindingKind::Mouse => {
            let label = match binding.code {
                1 => "Mouse Left",
                2 => "Mouse Right",
                3 => "Mouse Middle",
                4 => "Mouse X1 (Back)",
                5 => "Mouse X2 (Fwd)",
                _ => "Mouse?",
            };
            parts.push(label.to_string());
        }
    }
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_color_roundtrip() {
        assert_eq!(parse_hex_color("#00ff88"), (0, 255, 136));
        assert_eq!(parse_hex_color("0f8"), (0, 255, 136));
        assert_eq!(format_hex_color(0, 255, 136), "#00FF88");
    }

    #[test]
    fn color_dist_math() {
        assert_eq!(color_distance((0, 0, 0), (0, 0, 0)), 0.0);
        assert!((color_distance((255, 0, 0), (0, 0, 0)) - 255.0).abs() < 1e-6);
        assert!((color_distance((10, 20, 30), (13, 24, 30)) - 5.0).abs() < 1e-6);
    }

    #[test]
    fn vk_display_formatting() {
        assert_eq!(vk_name(0x75), "F6");
        assert_eq!(vk_name(0x4D), "M");
        let b = HotkeyBinding::key(0x4D, true, false, true, "");
        assert_eq!(format_hotkey_display(&b), "Ctrl+Shift+M");
    }

    #[test]
    fn locale_mapping_covers_supported_languages_and_fallback() {
        assert_eq!(map_locale_to_lang("en-US"), "en");
        assert_eq!(map_locale_to_lang("pt-PT"), "pt");
        assert_eq!(map_locale_to_lang("pt_BR"), "pt");
        assert_eq!(map_locale_to_lang("es-ES"), "es");
        assert_eq!(map_locale_to_lang("fr-FR"), "fr");
        assert_eq!(map_locale_to_lang("de-DE"), "de");
        assert_eq!(map_locale_to_lang("it-IT"), "it");
        assert_eq!(map_locale_to_lang("nl-NL"), "nl");
        assert_eq!(map_locale_to_lang("pl-PL"), "pl");
        assert_eq!(map_locale_to_lang("ru-RU"), "ru");
        assert_eq!(map_locale_to_lang("ja-JP"), "ja");
        assert_eq!(map_locale_to_lang("zh-CN"), "zh");
        assert_eq!(map_locale_to_lang("zh-TW"), "zh");
        assert_eq!(map_locale_to_lang("sv-SE"), "en");
        assert_eq!(map_locale_to_lang(""), "en");
    }
}
