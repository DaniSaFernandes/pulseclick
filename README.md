<p align="center">
  <img src="assets/logo.png" width="128" alt="PulseClick Logo" />
</p>

<h1 align="center">PulseClick</h1>

A full-featured, ultra-lightweight (~2 MB) native Windows autoclicker, multi-point sequence builder, global macro recorder, and smart-trigger automation suite built with Rust, Win32 APIs, and Edge WebView2.

## Features

- **Simple & Advanced Modes**: Starts in a compact, uncluttered **Simple Mode** (`440 × 596`) with just Click Speed (CPS or Interval), Button/Type, Repeat, Target, Hotkey, and Start/Stop. Toggle **Advanced Mode** anytime in one click for the full 8-tab studio — window size is remembered automatically, and switching to a sequence/macro profile auto-expands.
- **Precision Auto Clicker**: Target CPS (`0.01–10,000`) or exact `H:M:S:ms:µs` interval with `timeBeginPeriod(1)` + hybrid spin-wait timing, Uniform & Gaussian humanizer jitter, configurable press/hold duration + jitter, Burst mode, CPS Ramp mode, Repeat limits (infinite / click count / duration), Start countdown, and modifier key holds (`Ctrl` / `Alt` / `Shift` / `Win`).
- **Buttons & Actions**: Left, Right, Middle, X1 (Back), X2 (Forward); Single, Double, Triple, Hold Down, Release Only, and 4-way Scroll.
- **Cursor Targeting & Dispatch**: Follow cursor, Fixed coordinate, or Random Region (Uniform or centered Gaussian) with Instant / Linear / Humanized Cubic Bézier movement, cursor restore, and `SendInput` / Legacy `mouse_event` / Background `PostMessage` backends.
- **Multi-Point Sequence Builder**: Chain Click, Move, Drag & Drop, Scroll, Wait (fixed or random range), Key Press, Unicode Type Text, and Wait Pixel steps with drag-and-drop reordering, per-step repeats, and **on-screen click-through numbered pin markers**.
- **Global Macro Recorder & Library**: Low-level `WH_MOUSE_LL` + `WH_KEYBOARD_LL` recorder (ignores synthetic injected input so it never loops), smart move decimation, playback speed (`0.1×–20×`), timing jitter, inline event editor, JSON import/export, and one-click **Convert → Sequence**.
- **Smart Triggers & Targeting**: Window targeting (pick window or choose from list, client-relative coordinates, auto-pause on focus loss, auto-stop on close, title filter), Pixel Color Triggers (live RGB distance + tolerance slider + 8× magnifier loupe), Idle/AFK start trigger, auto-pause on physical user mouse movement, and wall-clock Start/Stop scheduler.
- **Global Hotkeys & Safety**: Works inside any app or full-screen game with keyboard combos or Middle/X1/X2 mouse buttons, Toggle or Hold-to-Click mode, built-in `Ctrl+Shift+Esc` emergency kill-switch, optional top-left `(0,0)` fail-safe corner stop, anti-self-click guard (except inside the built-in Test Pad), and guaranteed button/modifier release on stop or exit.
- **Native Overlays & System Tray**: Full virtual-screen 8× Magnifier Crosshair/Color/Region Picker (with arrow-key 1px nudging), click-through Pin Markers overlay, draggable always-on-top Mini Floating HUD pill, and dynamic color-coded system tray icon with profile switcher.
- **Built-In Click Test Pad, Profiles & Customization**: Measure real CPS, peak CPS, average interval, and jitter stddev with a live canvas waveform (plus target CPS reference line); 6 starter presets + one-click Quick Presets strip + custom profiles with JSON import/export; **11 languages with Windows auto-detect** (`English` always first, plus `Português`, `Español`, `Français`, `Deutsch`, `Italiano`, `Nederlands`, `Polski`, `Русский`, `日本語`, `简体中文`), 5 accent colors, 3 dark surface themes (Obsidian / Midnight OLED / Cool Slate), live smart diagnostics & hotkey conflict detection, optional launch at Windows startup, single-instance protection, UIPI elevation warning, lifetime stats, and activity log.

## Download

Grab the standalone **`pulseclick.exe`** (~2 MB, requires Windows 10/11 with Edge WebView2) from the [Releases](https://github.com/DaniSaFernandes/pulseclick/releases) page.

## Default Global Hotkeys

| Action | Hotkey |
| --- | --- |
| Start / Stop Clicking | `F6` |
| Pause / Resume | `F7` |
| Panic Emergency Stop | `F8` (or `Ctrl+Shift+Esc` always) |
| Record / Stop Macro | `F9` |
| Play / Stop Macro | `F10` |
| Quick Pick Coordinate | `F11` |
| Toggle Mini Floating HUD | `Ctrl+Shift+M` |

## Build & Run

```powershell
cargo test
cargo build --release
.\target\release\pulseclick.exe
```

Configuration, custom profiles, and saved macros are stored in `%APPDATA%\PulseClick\`.

## License

Copyright © 2026 DaniSaFernandes. **All Rights Reserved.** See [LICENSE](LICENSE) for full terms — personal, non-commercial use of official releases is permitted; redistribution, modification, and resale are prohibited. The software is provided "as is" without warranty.
