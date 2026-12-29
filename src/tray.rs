use crate::models::{EngineState, ProfileData};
use crate::win_util::to_wide_null;
use parking_lot::Mutex;
use std::sync::{Arc, OnceLock};
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, GetCursorPos, PostMessageW, RegisterClassW, SetForegroundWindow,
    TrackPopupMenu, HICON, ICONINFO, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_LBUTTONDBLCLK, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

const WM_TRAY_CALLBACK: u32 = WM_APP + 42;
const TRAY_ICON_ID: u32 = 1;

const IDM_SHOW: usize = 1001;
const IDM_START_STOP: usize = 1002;
const IDM_PAUSE_RESUME: usize = 1003;
const IDM_PANIC: usize = 1004;
const IDM_TOGGLE_HUD: usize = 1005;
const IDM_TOGGLE_PINS: usize = 1006;
const IDM_EXIT: usize = 1007;
const IDM_PROFILE_BASE: usize = 2000;

#[derive(Debug, Clone)]
pub enum TrayCommand {
    Show,
    ToggleStartStop,
    TogglePause,
    PanicStop,
    ToggleHud,
    TogglePins,
    SwitchProfile(String),
    Exit,
}

struct TrayContext {
    hwnd: usize,
    cur_state: EngineState,
    last_tip_update: Option<Instant>,
    hud_on: bool,
    pins_on: bool,
    lang: String,
    active_profile_id: String,
    profiles: Vec<ProfileData>,
    hicon_idle: usize,
    hicon_run: usize,
    hicon_warn: usize,
    hicon_rec: usize,
    on_cmd: Option<Arc<dyn Fn(TrayCommand) + Send + Sync>>,
}

static TRAY_CTX: OnceLock<Mutex<Option<TrayContext>>> = OnceLock::new();
fn tray_slot() -> &'static Mutex<Option<TrayContext>> {
    TRAY_CTX.get_or_init(|| Mutex::new(None))
}
static TRAY_CLASS_REG: OnceLock<()> = OnceLock::new();

fn build_circle_hicon(r: u8, g: u8, b: u8) -> HICON {
    let size = 32usize;
    let mut bgra = vec![0u8; size * size * 4];
    let c = (size as f32 - 1.0) / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            let d = (dx * dx + dy * dy).sqrt();
            let idx = (y * size + x) * 4;
            if d <= 15.0 && d >= 11.2 {
                // Dark crisp outer ring
                bgra[idx] = 28;
                bgra[idx + 1] = 24;
                bgra[idx + 2] = 18;
                bgra[idx + 3] = 255;
            } else if d < 11.2 && d >= 8.2 {
                // Glowing accent ring
                bgra[idx] = b;
                bgra[idx + 1] = g;
                bgra[idx + 2] = r;
                bgra[idx + 3] = 255;
            } else if d < 8.2 && d >= 4.2 {
                // Dark gap
                bgra[idx] = 24;
                bgra[idx + 1] = 20;
                bgra[idx + 2] = 16;
                bgra[idx + 3] = 255;
            } else if d < 4.2 {
                // Bright center dot
                bgra[idx] = b;
                bgra[idx + 1] = g;
                bgra[idx + 2] = r;
                bgra[idx + 3] = 255;
            }
        }
    }
    unsafe {
        let mask_bytes = vec![0u8; size * size / 8];
        let hbm_color = CreateBitmap(size as i32, size as i32, 1, 32, Some(bgra.as_ptr() as *const _));
        let hbm_mask = CreateBitmap(size as i32, size as i32, 1, 1, Some(mask_bytes.as_ptr() as *const _));
        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(hbm_color.into());
        let _ = DeleteObject(hbm_mask.into());
        icon
    }
}

pub fn init_tray<F>(profiles: Vec<ProfileData>, active_profile_id: String, lang: String, on_cmd: F)
where
    F: Fn(TrayCommand) + Send + Sync + 'static,
{
    let class_name = to_wide_null("PulseClickTrayClass");
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        TRAY_CLASS_REG.get_or_init(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(tray_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let hwnd = CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(to_wide_null("PulseClick Tray").as_ptr()),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();

        let hicon_idle = build_circle_hicon(148, 163, 184);
        let hicon_run = build_circle_hicon(16, 185, 129);
        let hicon_warn = build_circle_hicon(245, 158, 11);
        let hicon_rec = build_circle_hicon(239, 68, 68);

        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_ID;
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_CALLBACK;
        nid.hIcon = hicon_idle;
        write_tip(&mut nid.szTip, "PulseClick — Ready");
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        *tray_slot().lock() = Some(TrayContext {
            hwnd: hwnd.0 as usize,
            cur_state: EngineState::Idle,
            last_tip_update: None,
            hud_on: false,
            pins_on: false,
            lang,
            active_profile_id,
            profiles,
            hicon_idle: hicon_idle.0 as usize,
            hicon_run: hicon_run.0 as usize,
            hicon_warn: hicon_warn.0 as usize,
            hicon_rec: hicon_rec.0 as usize,
            on_cmd: Some(Arc::new(on_cmd)),
        });
    }
}

pub fn update_tray_state(
    state: EngineState,
    cps: f64,
    clicks: u64,
    hud_on: bool,
    pins_on: bool,
    profiles: Option<Vec<ProfileData>>,
    active_profile_id: Option<String>,
) {
    let mut slot = tray_slot().lock();
    let Some(ctx) = slot.as_mut() else {
        return;
    };
    ctx.hud_on = hud_on;
    ctx.pins_on = pins_on;
    if let Some(p) = profiles {
        ctx.profiles = p;
    }
    if let Some(id) = active_profile_id {
        ctx.active_profile_id = id;
    }
    let state_changed = ctx.cur_state != state;
    let should_refresh_tip = state != EngineState::Idle
        && ctx
            .last_tip_update
            .map(|t| t.elapsed().as_millis() >= 550)
            .unwrap_or(true);
    if state_changed || should_refresh_tip {
        ctx.cur_state = state;
        ctx.last_tip_update = Some(Instant::now());
        let icon = match state {
            EngineState::Idle => HICON(ctx.hicon_idle as *mut _),
            EngineState::Running => HICON(ctx.hicon_run as *mut _),
            EngineState::Recording => HICON(ctx.hicon_rec as *mut _),
            EngineState::Paused | EngineState::WaitingTrigger | EngineState::Countdown => {
                HICON(ctx.hicon_warn as *mut _)
            }
        };
        let label = match state {
            EngineState::Idle => "PulseClick — Ready".to_string(),
            EngineState::Running => format!("PulseClick — ACTIVE · {:.1} CPS · {}", cps, clicks),
            EngineState::Paused => format!("PulseClick — PAUSED · {} clicks", clicks),
            EngineState::WaitingTrigger => "PulseClick — Waiting for trigger".to_string(),
            EngineState::Countdown => "PulseClick — Countdown".to_string(),
            EngineState::Recording => "PulseClick — RECORDING MACRO".to_string(),
        };
        unsafe {
            let mut nid = NOTIFYICONDATAW::default();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = HWND(ctx.hwnd as *mut _);
            nid.uID = TRAY_ICON_ID;
            nid.uFlags = NIF_ICON | NIF_TIP;
            nid.hIcon = icon;
            write_tip(&mut nid.szTip, &label);
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

pub fn destroy_tray() {
    if let Some(ctx) = tray_slot().lock().take() {
        unsafe {
            let mut nid = NOTIFYICONDATAW::default();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = HWND(ctx.hwnd as *mut _);
            nid.uID = TRAY_ICON_ID;
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = DestroyIcon(HICON(ctx.hicon_idle as *mut _));
            let _ = DestroyIcon(HICON(ctx.hicon_run as *mut _));
            let _ = DestroyIcon(HICON(ctx.hicon_warn as *mut _));
            let _ = DestroyIcon(HICON(ctx.hicon_rec as *mut _));
            let _ = DestroyWindow(HWND(ctx.hwnd as *mut _));
        }
    }
}

fn write_tip(dest: &mut [u16; 128], text: &str) {
    let encoded: Vec<u16> = text.encode_utf16().take(127).collect();
    for slot in dest.iter_mut() {
        *slot = 0;
    }
    for (i, ch) in encoded.iter().enumerate() {
        dest[i] = *ch;
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_TRAY_CALLBACK {
        let ev = (lparam.0 & 0xFFFF) as u32;
        if ev == WM_LBUTTONDBLCLK {
            dispatch_cmd(TrayCommand::Show);
            return LRESULT(0);
        }
        if ev == WM_RBUTTONUP {
            unsafe { show_context_menu(hwnd) };
            return LRESULT(0);
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn dispatch_cmd(cmd: TrayCommand) {
    let cb = tray_slot()
        .lock()
        .as_ref()
        .and_then(|c| c.on_cmd.clone());
    if let Some(f) = cb {
        f(cmd);
    }
}

pub fn set_tray_language(lang: &str) {
    if let Some(ctx) = tray_slot().lock().as_mut() {
        ctx.lang = lang.to_string();
    }
}

fn tray_labels(lang: &str) -> (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str) {
    // (open, start, stop, pause, resume, panic, hud, pins, profiles, exit)
    match lang {
        "pt" => ("Abrir PulseClick", "Iniciar cliques", "Parar cliques", "Pausar", "Retomar", "Parar Tudo (Libertar)", "Mini HUD flutuante", "Pinos no ecrã", "Perfis", "Sair do PulseClick"),
        "es" => ("Abrir PulseClick", "Iniciar clics", "Detener clics", "Pausar", "Reanudar", "Parada total (Liberar)", "Mini HUD flotante", "Pines en pantalla", "Perfiles", "Salir de PulseClick"),
        "fr" => ("Ouvrir PulseClick", "Démarrer", "Arrêter", "Pause", "Reprendre", "Arrêt d'urgence", "Mini HUD flottant", "Repères à l'écran", "Profils", "Quitter PulseClick"),
        "de" => ("PulseClick öffnen", "Klicken starten", "Klicken stoppen", "Pause", "Fortsetzen", "Not-Stopp (Alles lösen)", "Mini-HUD einblenden", "Bildschirm-Pins", "Profile", "PulseClick beenden"),
        "it" => ("Apri PulseClick", "Avvia clic", "Ferma clic", "Pausa", "Riprendi", "Arresto emergenza", "Mini HUD mobile", "Segnalini schermo", "Profili", "Esci da PulseClick"),
        "nl" => ("PulseClick openen", "Start klikken", "Stop klikken", "Pauzeren", "Hervatten", "Noodstop (Alles los)", "Zwevende Mini-HUD", "Schermpinnen", "Profielen", "PulseClick afsluiten"),
        "pl" => ("Otwórz PulseClick", "Start klikania", "Stop klikania", "Wstrzymaj", "Wznów", "Stop awaryjny", "Mini HUD", "Znaczniki ekranu", "Profile", "Zamknij PulseClick"),
        "ru" => ("Открыть PulseClick", "Начать клики", "Остановить клики", "Пауза", "Продолжить", "Экстренный стоп", "Мини-HUD", "Метки на экране", "Профили", "Выход"),
        "ja" => ("PulseClickを開く", "クリック開始", "クリック停止", "一時停止", "再開", "緊急停止（全解除）", "ミニHUD表示", "画面ピン表示", "プロファイル", "終了"),
        "zh" => ("打开 PulseClick", "开始点击", "停止点击", "暂停", "继续", "紧急停止（释放全部）", "浮动迷你 HUD", "屏幕标点", "配置档", "退出 PulseClick"),
        _ => ("Open PulseClick", "Start Clicking", "Stop Clicking", "Pause", "Resume", "Panic Stop (Release All)", "Floating Mini HUD", "On-Screen Pin Markers", "Profiles", "Exit PulseClick"),
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    let (is_running, is_paused, hud_on, pins_on, lang, active_id, profiles) = {
        let slot = tray_slot().lock();
        let Some(ctx) = slot.as_ref() else {
            return;
        };
        let running = matches!(
            ctx.cur_state,
            EngineState::Running | EngineState::Paused | EngineState::WaitingTrigger | EngineState::Countdown
        );
        (
            running,
            ctx.cur_state == EngineState::Paused,
            ctx.hud_on,
            ctx.pins_on,
            ctx.lang.clone(),
            ctx.active_profile_id.clone(),
            ctx.profiles.clone(),
        )
    };
    let (lbl_open, lbl_start, lbl_stop, lbl_pause, lbl_resume, lbl_panic, lbl_hud, lbl_pins, lbl_prof, lbl_exit) =
        tray_labels(&lang);

    unsafe {
        let hmenu = CreatePopupMenu().unwrap_or_default();
        let show_w = to_wide_null(lbl_open);
        let _ = AppendMenuW(hmenu, MF_STRING, IDM_SHOW, PCWSTR(show_w.as_ptr()));
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

        let ss_w = to_wide_null(if is_running { lbl_stop } else { lbl_start });
        let _ = AppendMenuW(hmenu, MF_STRING, IDM_START_STOP, PCWSTR(ss_w.as_ptr()));

        if is_running {
            let pr_w = to_wide_null(if is_paused { lbl_resume } else { lbl_pause });
            let _ = AppendMenuW(hmenu, MF_STRING, IDM_PAUSE_RESUME, PCWSTR(pr_w.as_ptr()));
        }

        let panic_w = to_wide_null(lbl_panic);
        let _ = AppendMenuW(hmenu, MF_STRING, IDM_PANIC, PCWSTR(panic_w.as_ptr()));

        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

        let hud_w = to_wide_null(lbl_hud);
        let _ = AppendMenuW(
            hmenu,
            MF_STRING | if hud_on { MF_CHECKED } else { MF_UNCHECKED },
            IDM_TOGGLE_HUD,
            PCWSTR(hud_w.as_ptr()),
        );
        let pin_w = to_wide_null(lbl_pins);
        let _ = AppendMenuW(
            hmenu,
            MF_STRING | if pins_on { MF_CHECKED } else { MF_UNCHECKED },
            IDM_TOGGLE_PINS,
            PCWSTR(pin_w.as_ptr()),
        );

        let sub = CreatePopupMenu().unwrap_or_default();
        for (i, p) in profiles.iter().enumerate() {
            let name_w = to_wide_null(&p.name);
            let _ = AppendMenuW(
                sub,
                MF_STRING | if p.id == active_id { MF_CHECKED } else { MF_UNCHECKED },
                IDM_PROFILE_BASE + i,
                PCWSTR(name_w.as_ptr()),
            );
        }
        let prof_w = to_wide_null(lbl_prof);
        let _ = AppendMenuW(hmenu, MF_POPUP, sub.0 as usize, PCWSTR(prof_w.as_ptr()));

        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
        let exit_w = to_wide_null(lbl_exit);
        let _ = AppendMenuW(hmenu, MF_STRING, IDM_EXIT, PCWSTR(exit_w.as_ptr()));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            hmenu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | windows::Win32::UI::WindowsAndMessaging::TPM_RETURNCMD,
            pt.x,
            pt.y,
            Some(0),
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(hmenu);

        let id = selected.0 as usize;
        match id {
            IDM_SHOW => dispatch_cmd(TrayCommand::Show),
            IDM_START_STOP => dispatch_cmd(TrayCommand::ToggleStartStop),
            IDM_PAUSE_RESUME => dispatch_cmd(TrayCommand::TogglePause),
            IDM_PANIC => dispatch_cmd(TrayCommand::PanicStop),
            IDM_TOGGLE_HUD => dispatch_cmd(TrayCommand::ToggleHud),
            IDM_TOGGLE_PINS => dispatch_cmd(TrayCommand::TogglePins),
            IDM_EXIT => dispatch_cmd(TrayCommand::Exit),
            x if x >= IDM_PROFILE_BASE && x < IDM_PROFILE_BASE + profiles.len() => {
                dispatch_cmd(TrayCommand::SwitchProfile(profiles[x - IDM_PROFILE_BASE].id.clone()));
            }
            _ => {}
        }
    }
}
