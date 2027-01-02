(() => {
  const $ = (id) => document.getElementById(id);
  const ipc = (cmd, payload = {}) => {
    if (window.ipc && window.ipc.postMessage) {
      window.ipc.postMessage(JSON.stringify({ cmd, payload }));
    }
  };

  let state = {
    config: null,
    profiles: [],
    macros: [],
    windows: [],
    telemetry: null,
    capturingTarget: null,
    detectedLanguage: "en",
  };

  let saveTimer = null;
  function scheduleSave() {
    if (!state.config) return;
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      saveTimer = null;
      ipc("save_config", state.config);
    }, 90);
  }
  function flushSave() {
    if (!state.config) return;
    if (saveTimer) {
      clearTimeout(saveTimer);
      saveTimer = null;
      ipc("save_config", state.config);
    }
  }

  function toast(message, level = "ok") {
    const el = document.createElement("div");
    el.className = `toast ${level}`;
    el.textContent = message;
    $("toastHost").appendChild(el);
    setTimeout(() => el.remove(), 2900);
  }

  function fmtTime(sec) {
    sec = Math.max(0, Number(sec) || 0);
    if (sec < 60) return `${sec.toFixed(1)}s`;
    const m = Math.floor(sec / 60);
    const s = Math.floor(sec % 60);
    if (m < 60) return `${m}m ${s}s`;
    const h = Math.floor(m / 60);
    return `${h}h ${m % 60}m`;
  }

  function setActiveSeg(container, val) {
    container.querySelectorAll("button").forEach((b) => {
      b.classList.toggle("active", b.dataset.val === val || b.dataset.mode === val);
    });
  }

  function uid() {
    return "id-" + Math.random().toString(36).slice(2, 10) + "-" + Date.now().toString(36);
  }

  function escHtml(s) {
    return String(s ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  // =========================================================================
  // I18N (11 languages — English ALWAYS first, Auto-detects Windows PC locale)
  // =========================================================================
  const LANGUAGES = window.PULSE_LANGUAGES || [{ code: "en", label: "English" }];
  const I18N = window.PULSE_I18N || { en: {} };

  function langLabel(code) {
    const found = LANGUAGES.find((l) => l.code === code);
    return found ? found.label : code;
  }

  function effectiveLang() {
    const pref = (state.config?.prefs?.language || "auto").toLowerCase();
    if (!pref || pref === "auto") return state.detectedLanguage || "en";
    return I18N[pref] ? pref : "en";
  }

  function tr(key) {
    const lang = effectiveLang();
    return (I18N[lang] && I18N[lang][key] !== undefined)
      ? I18N[lang][key]
      : (I18N.en && I18N.en[key] !== undefined ? I18N.en[key] : key);
  }

  function populateLanguageSelectors() {
    const det = langLabel(state.detectedLanguage || "en");
    const autoText = String(tr("auto_label")).replace("{lang}", det);
    const curVal = state.config?.prefs?.language || "auto";
    // English is strictly FIRST in every language selector!
    const html = LANGUAGES.map((l) => {
      const label = l.code === "auto" ? autoText : l.label;
      return `<option value="${l.code}" ${curVal === l.code ? "selected" : ""}>${escHtml(label)}</option>`;
    }).join("");
    ["langQuickSelect", "langPicker", "langSimpleSelect"].forEach((id) => {
      const el = $(id);
      if (el) el.innerHTML = html;
    });
  }

  function formatEveryMs(ms) {
    if (ms >= 1000) return `${(ms / 1000).toFixed(ms % 1000 === 0 ? 0 : 2)} s`;
    if (ms >= 1) return `${ms >= 10 ? ms.toFixed(0) : ms.toFixed(1)} ms`;
    return `${ms.toFixed(2)} ms`;
  }

  function updateSimpleDynamicText() {
    if (!state.config) return;
    const c = state.config.clicker;
    const hk = state.config.hotkeys;
    const pinBtn = $("btnSimplePin");
    if (pinBtn) pinBtn.title = tr("simple_pin_tip");
    const em = $("simpleEmergencyText");
    if (em) em.textContent = String(tr("simple_emergency")).replace("{key}", hk.panic_stop?.display || "F8");
    const hint = $("simpleIntervalHint");
    if (hint) {
      const ms = 1000 / Math.max(0.01, Number(c.target_cps) || 1);
      hint.textContent = String(tr("simple_every")).replace("{ms}", formatEveryMs(ms));
    }
    const hkBtn = $("btnSimpleHotkey");
    if (hkBtn) {
      const cap = state.capturingTarget === "toggle_start_stop";
      hkBtn.classList.toggle("capturing", cap);
      hkBtn.textContent = cap ? tr("hk_capture_prompt") : (hk.toggle_start_stop?.display || tr("hk_unbound"));
    }
  }

  function applyLang() {
    const lang = effectiveLang();
    document.querySelectorAll("[data-i18n]").forEach((el) => {
      const v = tr(el.dataset.i18n);
      if (typeof v === "string") el.textContent = v;
    });
    populateLanguageSelectors();
    updateSimpleDynamicText();
    document.documentElement.lang = lang;
  }

  // Modal Helper (with Enter / Esc / Auto-focus)
  let modalConfirmCb = null;
  function openModal(title, bodyHtml, confirmLabel, onConfirm) {
    $("modalTitle").textContent = title;
    $("modalBody").innerHTML = bodyHtml;
    $("modalConfirm").textContent = confirmLabel || "Confirm";
    modalConfirmCb = onConfirm;
    $("modalBackdrop").classList.remove("hidden");
    const firstInp = $("modalBody").querySelector("input, textarea");
    if (firstInp) setTimeout(() => firstInp.focus(), 20);
  }
  function closeModal() {
    $("modalBackdrop").classList.add("hidden");
    modalConfirmCb = null;
  }
  $("modalClose").onclick = closeModal;
  $("modalCancel").onclick = closeModal;
  $("modalBackdrop").addEventListener("click", (e) => {
    if (e.target === $("modalBackdrop")) closeModal();
  });
  $("modalConfirm").onclick = () => {
    const cb = modalConfirmCb;
    closeModal();
    if (cb) cb();
  };
  window.addEventListener("keydown", (e) => {
    if (!$("modalBackdrop").classList.contains("hidden")) {
      if (e.key === "Escape") {
        e.preventDefault();
        closeModal();
      } else if (e.key === "Enter" && e.target.tagName !== "TEXTAREA") {
        e.preventDefault();
        $("modalConfirm").click();
      }
    }
  });

  function downloadJsonFile(filename, jsonStr) {
    try {
      const blob = new Blob([jsonStr], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = filename;
      document.body.appendChild(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    } catch (_) {}
  }

  function confirmDialog(title, msg, confirmLabel, onConfirm) {
    openModal(title, `<p style="margin:0;color:var(--text-muted);line-height:1.5">${escHtml(msg)}</p>`, confirmLabel, onConfirm);
  }

  function cancelHotkeyCaptureIfActive() {
    if (state.capturingTarget) {
      state.capturingTarget = null;
      ipc("cancel_capture_hotkey");
    }
  }

  function setUiMode(mode) {
    if (!state.config || (mode !== "simple" && mode !== "advanced")) return;
    cancelHotkeyCaptureIfActive();
    ipc("set_allow_self_click_temp", { allow: false });
    flushSave();
    state.config.prefs.ui_mode = mode;
    if (mode === "simple") state.config.mode = "clicker";
    document.documentElement.dataset.uiMode = mode;
    setActiveUiModeButtons(mode);
    ipc("set_ui_mode", { mode });
  }

  function setActiveUiModeButtons(mode) {
    ["uiModeSwitchSimple", "uiModeSwitchAdv"].forEach((id) => {
      const el = $(id);
      if (!el) return;
      el.querySelectorAll("button").forEach((b) => {
        b.classList.toggle("active", b.dataset.ui === mode);
      });
    });
  }

  window.addEventListener("blur", () => {
    ipc("set_allow_self_click_temp", { allow: false });
  });

  // Navigation
  $("navList").addEventListener("click", (e) => {
    const btn = e.target.closest(".nav-item");
    if (!btn) return;
    const tab = btn.dataset.tab;
    cancelHotkeyCaptureIfActive();
    ipc("set_allow_self_click_temp", { allow: false });
    document.querySelectorAll(".nav-item").forEach((b) => b.classList.toggle("active", b === btn));
    document.querySelectorAll(".view").forEach((v) => v.classList.toggle("active", v.id === `view-${tab}`));
    if (tab === "triggers") ipc("list_windows");
    if (tab === "testpad") resizeChart();
  });

  function switchTab(tab) {
    const btn = document.querySelector(`.nav-item[data-tab="${tab}"]`);
    if (btn) btn.click();
  }

  // UI Mode switches
  ["uiModeSwitchSimple", "uiModeSwitchAdv"].forEach((id) => {
    const el = $(id);
    if (!el) return;
    el.addEventListener("click", (e) => {
      const b = e.target.closest("button");
      if (!b || !b.dataset.ui) return;
      setUiMode(b.dataset.ui);
    });
  });
  $("btnGoAdvanced").onclick = () => setUiMode("advanced");

  // Topbar & Sidebar controls
  $("btnStartStop").onclick = () => { flushSave(); ipc("toggle_start_stop"); };
  $("btnPause").onclick = () => ipc("pause_resume");
  $("btnPanic").onclick = () => ipc("panic_stop");
  $("btnSimpleStartStop").onclick = () => { flushSave(); ipc("toggle_start_stop"); };
  $("btnSimplePause").onclick = () => ipc("pause_resume");
  $("btnSimplePin").onclick = () => {
    if (!state.config) return;
    state.config.prefs.always_on_top = !state.config.prefs.always_on_top;
    renderAll();
    scheduleSave();
  };
  $("btnToggleHud").onclick = () => {
    if (!state.config) return;
    state.config.prefs.show_mini_hud = !state.config.prefs.show_mini_hud;
    renderAll();
    scheduleSave();
  };
  $("btnTogglePins").onclick = () => {
    if (!state.config) return;
    state.config.prefs.show_pin_overlay = !state.config.prefs.show_pin_overlay;
    renderAll();
    scheduleSave();
  };
  $("profileQuickSelect").onchange = (e) => {
    ipc("load_profile", { id: e.target.value });
  };

  function onLanguageChange(val) {
    if (!state.config) return;
    state.config.prefs.language = val;
    applyLang();
    renderAll();
    scheduleSave();
    const resolved = effectiveLang();
    toast(String(tr("lang_switched")).replace("{lang}", langLabel(resolved)));
  }
  $("langQuickSelect").onchange = (e) => onLanguageChange(e.target.value);
  $("langPicker").onchange = (e) => onLanguageChange(e.target.value);
  $("langSimpleSelect").onchange = (e) => onLanguageChange(e.target.value);
  $("quickPresets").addEventListener("click", (e) => {
    const b = e.target.closest(".qpreset");
    if (!b) return;
    ipc("load_profile", { id: b.dataset.preset });
    toast(`Preset loaded: ${b.textContent}`);
  });

  // Engine mode switch
  $("engineModeSwitch").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !state.config) return;
    state.config.mode = b.dataset.mode;
    setActiveSeg($("engineModeSwitch"), state.config.mode);
    scheduleSave();
  });

  // =========================================================================
  // RENDER CONFIG -> DOM
  // =========================================================================
  function renderAll() {
    const cfg = state.config;
    if (!cfg) return;
    const uiMode = cfg.prefs.ui_mode === "advanced" ? "advanced" : "simple";
    document.documentElement.dataset.uiMode = uiMode;
    setActiveUiModeButtons(uiMode);
    document.documentElement.dataset.accent = cfg.prefs.accent || "emerald";
    document.documentElement.dataset.surface = cfg.prefs.surface || "obsidian";
    applyLang();

    $("btnSimplePin").classList.toggle("active", !!cfg.prefs.always_on_top);
    $("btnToggleHud").classList.toggle("active", !!cfg.prefs.show_mini_hud);
    $("btnTogglePins").classList.toggle("active", !!cfg.prefs.show_pin_overlay);
    setActiveSeg($("engineModeSwitch"), cfg.mode);

    // Clicker fields
    const c = cfg.clicker;
    setActiveSeg($("intervalModeSeg"), c.interval_mode);
    $("intervalCpsPane").classList.toggle("hidden", c.interval_mode !== "cps");
    $("intervalFixedPane").classList.toggle("hidden", c.interval_mode !== "fixed");
    $("targetCps").value = c.target_cps;
    $("targetCpsSlider").value = Math.min(120, Math.max(1, c.target_cps));
    $("intHours").value = c.hours;
    $("intMinutes").value = c.minutes;
    $("intSeconds").value = c.seconds;
    $("intMs").value = c.milliseconds;
    $("intUs").value = c.microseconds;
    updateComputedInterval();

    // Simple Mode mirrors
    setActiveSeg($("simpleSpeedMode"), c.interval_mode);
    $("simpleCpsPane").classList.toggle("hidden", c.interval_mode !== "cps");
    $("simpleIntPane").classList.toggle("hidden", c.interval_mode !== "fixed");
    $("simpleCpsInput").value = c.target_cps;
    $("simpleCpsSlider").value = Math.min(100, Math.max(1, c.target_cps));
    $("simpleMin").value = c.minutes;
    $("simpleSec").value = c.seconds;
    $("simpleMs").value = c.milliseconds;
    $("simpleButton").value = c.button;
    if (Array.from($("simpleClickType").options).some((o) => o.value === c.click_type)) {
      $("simpleClickType").value = c.click_type;
    }
    setActiveSeg($("simpleRepeatSeg"), c.repeat_mode);
    $("simpleRepeatCountRow").classList.toggle("hidden", c.repeat_mode !== "count");
    $("simpleRepeatCount").value = c.repeat_count;
    setActiveSeg($("simpleLocSeg"), c.location_mode);
    $("simpleFixedRow").classList.toggle("hidden", c.location_mode !== "fixed_point");
    $("simpleCoordPill").textContent = `${c.fixed_x}, ${c.fixed_y}`;

    $("jitterEnabled").checked = c.jitter_enabled;
    $("jitterDist").value = c.jitter_distribution;
    $("jitterPct").value = c.jitter_percent;
    $("jitterMs").value = c.jitter_ms;
    $("minIntervalMs").value = c.min_interval_ms;
    $("maxIntervalMs").value = c.max_interval_ms;

    $("dispatchBackend").value = c.backend;
    $("mouseButton").value = c.button;
    $("clickType").value = c.click_type;
    $("scrollNotches").value = c.scroll_notches;
    $("holdDurationMs").value = c.hold_duration_ms;
    $("holdJitterMs").value = c.hold_jitter_ms;
    $("modCtrl").checked = c.modifiers.ctrl;
    $("modAlt").checked = c.modifiers.alt;
    $("modShift").checked = c.modifiers.shift;
    $("modWin").checked = c.modifiers.win;
    $("startDelaySec").value = c.start_delay_sec;
    $("posJitterPx").value = c.position_jitter_px;

    setActiveSeg($("locationModeCards"), c.location_mode);
    $("locFixedPane").classList.toggle("hidden", c.location_mode !== "fixed_point");
    $("locRegionPane").classList.toggle("hidden", c.location_mode !== "random_region");
    $("fixedX").value = c.fixed_x;
    $("fixedY").value = c.fixed_y;
    $("regX").value = c.region.x;
    $("regY").value = c.region.y;
    $("regW").value = c.region.width;
    $("regH").value = c.region.height;
    $("regGaussian").checked = c.region_gaussian;
    $("movementStyle").value = c.movement_style;
    $("moveDurationMs").value = c.move_duration_ms;
    $("returnCursor").checked = c.return_cursor;

    setActiveSeg($("repeatModeCards"), c.repeat_mode);
    $("repeatCount").value = c.repeat_count;
    $("repeatDurationSec").value = c.repeat_duration_sec;

    $("burstEnabled").checked = c.burst_enabled;
    $("burstCount").value = c.burst_count;
    $("burstCooldownMs").value = c.burst_cooldown_ms;
    $("rampEnabled").checked = c.ramp_enabled;
    $("rampStartCps").value = c.ramp_start_cps;
    $("rampEndCps").value = c.ramp_end_cps;
    $("rampDurSec").value = c.ramp_duration_sec;

    // Sequence
    const seq = cfg.sequence;
    $("seqRepeatMode").value = seq.repeat_mode;
    $("seqRepeatVal").value = seq.repeat_mode === "duration" ? seq.repeat_duration_sec : seq.repeat_count;
    $("seqLoopDelay").value = seq.loop_delay_ms;
    $("seqStartDelay").value = seq.start_delay_sec;
    $("seqBackend").value = seq.backend;
    $("seqReturnCursor").checked = seq.return_cursor;
    $("navSeqCount").textContent = seq.steps.length;
    renderSequenceList();

    // Macro
    const mo = cfg.macro_options;
    $("recClicks").checked = mo.record_mouse_clicks;
    $("recWheel").checked = mo.record_mouse_wheel;
    $("recKeyboard").checked = mo.record_keyboard;
    $("recMoves").checked = mo.record_mouse_moves;
    $("recMoveDist").value = mo.move_min_distance_px;
    $("recMoveMs").value = mo.move_min_interval_ms;

    const mac = cfg.active_macro;
    $("macroName").value = mac.name;
    $("macroSpeed").value = mac.speed;
    $("macroJitter").value = mac.jitter_percent;
    $("macroRepeatMode").value = mac.repeat_mode;
    $("macroRepeatVal").value = mac.repeat_mode === "duration" ? mac.repeat_duration_sec : mac.repeat_count;
    $("macroLoopPause").value = mac.loop_pause_ms;
    $("navMacroCount").textContent = mac.events.length;
    $("macroEventCount").textContent = `${mac.events.length} events`;
    renderMacroEvents();
    renderMacroLibrary();

    // Triggers
    const t = cfg.triggers;
    $("winEnabled").checked = t.window.enabled;
    $("winFilter").value = t.window.title_filter;
    $("winClientRel").checked = t.window.client_relative;
    $("winPauseUnfocused").checked = t.window.pause_when_unfocused;
    $("winStopClosed").checked = t.window.stop_when_closed;
    renderWindowsSelect();

    $("pixelMode").value = t.pixel.mode;
    $("pxX").value = t.pixel.x;
    $("pxY").value = t.pixel.y;
    $("pxPoll").value = t.pixel.poll_interval_ms;
    $("pxColorHex").value = t.pixel.target_color_hex;
    if (/^#[0-9a-f]{6}$/i.test(t.pixel.target_color_hex)) {
      $("pxColorPicker").value = t.pixel.target_color_hex.toLowerCase();
    }
    $("pxTol").value = t.pixel.tolerance;
    $("pxTolLabel").textContent = t.pixel.tolerance;

    $("idleEnabled").checked = t.idle_start_enabled;
    $("idleSeconds").value = t.idle_start_seconds;
    $("movePauseEnabled").checked = t.auto_pause_on_mouse_move;
    $("movePausePx").value = t.mouse_move_threshold_px;
    $("movePauseResume").value = t.mouse_move_resume_sec;
    $("schedEnabled").checked = t.schedule_enabled;
    $("schedStart").value = t.schedule_start_time;
    $("schedStopEnabled").checked = t.schedule_stop_enabled;
    $("schedStop").value = t.schedule_stop_time;

    // Hotkeys
    const hk = cfg.hotkeys;
    $("kbdStartStop").textContent = hk.toggle_start_stop.display || "—";
    $("kbdSimpleStartStop").textContent = hk.toggle_start_stop.display || "—";
    $("kbdPanic").textContent = hk.panic_stop.display || "—";
    $("kbdRec").textContent = hk.record_macro.display || "—";
    $("kbdPlayMacro").textContent = hk.play_macro.display || "—";
    setActiveSeg($("hotkeyActMode"), hk.activation_mode);
    setActiveSeg($("simpleActMode"), hk.activation_mode);
    $("suppressHotkey").checked = hk.suppress_hotkey_key;
    updateSimpleDynamicText();
    renderHotkeys();

    // Profiles
    renderProfiles();

    // Settings
    const p = cfg.prefs;
    document.querySelectorAll("#accentPicker button").forEach((b) => {
      b.classList.toggle("active", b.dataset.val === p.accent);
    });
    setActiveSeg($("surfacePicker"), p.surface);
    $("prefAlwaysOnTop").checked = p.always_on_top;
    $("prefMinToTray").checked = p.minimize_to_tray_on_close;
    $("prefStartMin").checked = p.start_minimized;
    $("prefStartup").checked = p.launch_at_startup;
    $("prefSound").checked = p.sound_cues;
    $("prefSpin").checked = p.high_precision_spin;
    $("prefFailsafe").checked = p.failsafe_corner;
    $("prefAntiSelf").checked = p.anti_self_click;

    applyFieldStates();
    updateClickerSummary();
    updateSmartBanner();
    updateMacroDuration();
    updateSeqDuration();
  }

  function applyFieldStates() {
    if (!state.config) return;
    const c = state.config.clicker;
    const isScroll = c.click_type.startsWith("scroll_");
    const isNoHold = isScroll || c.click_type === "hold" || c.click_type === "release";
    $("scrollNotches").disabled = !isScroll;
    $("scrollNotches").parentElement.classList.toggle("is-dim", !isScroll);
    $("holdDurationMs").disabled = isNoHold;
    $("holdDurationMs").parentElement.classList.toggle("is-dim", isNoHold);
    $("holdJitterMs").disabled = isNoHold;
    $("holdJitterMs").parentElement.classList.toggle("is-dim", isNoHold);
    $("moveDurationMs").disabled = c.movement_style === "instant";
    $("moveDurationMs").parentElement.classList.toggle("is-dim", c.movement_style === "instant");
    $("jitterFields").classList.toggle("is-dim", !c.jitter_enabled);
    ["jitterDist", "jitterPct", "jitterMs", "minIntervalMs", "maxIntervalMs"].forEach((id) => {
      $(id).disabled = !c.jitter_enabled;
    });
    $("burstCount").disabled = !c.burst_enabled;
    $("burstCooldownMs").disabled = !c.burst_enabled;
    $("burstCount").parentElement.classList.toggle("is-dim", !c.burst_enabled);
    $("burstCooldownMs").parentElement.classList.toggle("is-dim", !c.burst_enabled);
    $("rampStartCps").disabled = !c.ramp_enabled;
    $("rampEndCps").disabled = !c.ramp_enabled;
    $("rampDurSec").disabled = !c.ramp_enabled;
    $("rampStartCps").parentElement.classList.toggle("is-dim", !c.ramp_enabled);
    $("rampEndCps").parentElement.classList.toggle("is-dim", !c.ramp_enabled);
    $("rampDurSec").parentElement.classList.toggle("is-dim", !c.ramp_enabled);
    $("repeatCount").disabled = c.repeat_mode !== "count";
    $("repeatDurationSec").disabled = c.repeat_mode !== "duration";
    $("repCountWrap").classList.toggle("is-dim", c.repeat_mode !== "count");
    $("repDurWrap").classList.toggle("is-dim", c.repeat_mode !== "duration");
    $("seqRepeatVal").disabled = state.config.sequence.repeat_mode === "infinite";
    $("macroRepeatVal").disabled = state.config.active_macro.repeat_mode === "infinite";
    $("recMoveDist").disabled = !state.config.macro_options.record_mouse_moves;
    $("recMoveMs").disabled = !state.config.macro_options.record_mouse_moves;
    $("idleSeconds").disabled = !state.config.triggers.idle_start_enabled;
    $("movePausePx").disabled = !state.config.triggers.auto_pause_on_mouse_move;
    $("movePauseResume").disabled = !state.config.triggers.auto_pause_on_mouse_move;
    $("schedStart").disabled = !state.config.triggers.schedule_enabled;
    $("schedStop").disabled = !(state.config.triggers.schedule_enabled && state.config.triggers.schedule_stop_enabled);
  }

  function findHotkeyConflicts() {
    const hk = state.config?.hotkeys;
    if (!hk) return new Set();
    const map = {};
    HK_DEFS.forEach((d) => {
      const b = hk[d.key];
      if (!b || !b.code) return;
      const sig = `${b.kind}:${b.code}:${b.ctrl ? 1 : 0}${b.alt ? 1 : 0}${b.shift ? 1 : 0}`;
      (map[sig] = map[sig] || []).push(d.key);
    });
    const dupes = new Set();
    Object.values(map).forEach((arr) => {
      if (arr.length > 1) arr.forEach((k) => dupes.add(k));
    });
    return dupes;
  }

  function effectiveIntervalMs() {
    const c = state.config.clicker;
    if (c.interval_mode === "cps") return 1000 / Math.max(0.01, Number(c.target_cps) || 1);
    return (c.hours * 3600 + c.minutes * 60 + c.seconds) * 1000 + c.milliseconds + c.microseconds / 1000;
  }

  function updateClickerSummary() {
    if (!state.config) return;
    const c = state.config.clicker;
    const btnMap = { left: "Left", right: "Right", middle: "Middle", x1: "X1", x2: "X2" };
    const typeMap = {
      single: "Single", double: "Double", triple: "Triple", hold: "Hold", release: "Release",
      scroll_up: "Scroll ↑", scroll_down: "Scroll ↓", scroll_left: "Scroll ←", scroll_right: "Scroll →",
    };
    const loc =
      c.location_mode === "current_cursor" ? "Follow Cursor"
      : c.location_mode === "fixed_point" ? `Fixed (${c.fixed_x}, ${c.fixed_y})`
      : `Region ${c.region.width}×${c.region.height}`;
    const intMs = Math.max(0.1, effectiveIntervalMs());
    const pace = c.ramp_enabled
      ? `Ramp ${c.ramp_start_cps}→${c.ramp_end_cps} CPS`
      : c.interval_mode === "cps"
      ? `${c.target_cps} CPS (${intMs >= 1 ? intMs.toFixed(1) : intMs.toFixed(2)} ms)`
      : `Every ${fmtTime(intMs / 1000)}`;
    const lim =
      c.repeat_mode === "infinite" ? "Until Stopped"
      : c.repeat_mode === "count" ? `${c.repeat_count} clicks ≈ ${fmtTime((c.repeat_count * intMs) / 1000)}`
      : `For ${fmtTime(c.repeat_duration_sec)}`;
    const mods = [c.modifiers.ctrl && "Ctrl", c.modifiers.alt && "Alt", c.modifiers.shift && "Shift", c.modifiers.win && "Win"].filter(Boolean);
    const modPrefix = mods.length ? mods.join("+") + "+" : "";
    $("clickerSummary").textContent = `${modPrefix}${btnMap[c.button] || c.button} · ${typeMap[c.click_type] || c.click_type} · ${pace} · ${loc} · ${lim}`;
  }

  function updateSmartBanner() {
    if (!state.config) return;
    const c = state.config.clicker;
    const t = state.config.triggers;
    const warnings = [];
    const isDanger = !!state.telemetry?.input_blocked_warning;
    if (isDanger) {
      warnings.push({ text: "Windows blocked SendInput — target app is likely elevated (Run PulseClick as Administrator)." });
    }
    if (c.backend === "post_message" && !t.window.hwnd) {
      warnings.push({ text: "Background PostMessage needs a Target Window selected.", action: "triggers", actionLabel: "Open Triggers" });
    }
    const intMs = effectiveIntervalMs();
    if (!c.click_type.startsWith("scroll_") && c.click_type !== "hold" && c.click_type !== "release" && c.hold_duration_ms > intMs * 0.95) {
      const cap = (1000 / Math.max(1, c.hold_duration_ms)).toFixed(1);
      warnings.push({ text: `Hold duration (${c.hold_duration_ms}ms) exceeds interval (${intMs.toFixed(1)}ms) — effective speed caps near ${cap} CPS.` });
    }
    if (c.jitter_enabled && c.min_interval_ms > c.max_interval_ms) {
      warnings.push({ text: "Jitter Min ms is greater than Max ms — values will clamp to target interval." });
    }
    if (c.interval_mode === "cps" && c.target_cps >= 250) {
      warnings.push({ text: "250+ CPS may saturate games or desktop apps — use F8 or Ctrl+Shift+Esc if needed." });
    }
    const conflicts = findHotkeyConflicts();
    if (conflicts.size > 0) {
      warnings.push({ text: "Duplicate hotkey binding detected — two actions share the same key.", action: "hotkeys", actionLabel: "Fix Hotkeys" });
    }
    const host = $("smartBanner");
    const simpleHost = $("simpleSmartBanner");
    const bannerKey = (isDanger ? "D:" : "W:") + warnings.map((w) => w.text).join("|");
    if (bannerKey === updateSmartBanner._lastKey) return;
    updateSmartBanner._lastKey = bannerKey;
    if (!warnings.length) {
      host.classList.add("hidden");
      host.innerHTML = "";
      if (simpleHost) {
        simpleHost.classList.add("hidden");
        simpleHost.innerHTML = "";
      }
      return;
    }
    const html = warnings
      .map(
        (w) => `<div class="smart-banner-row"><span>${escHtml(w.text)}</span>${
          w.action ? `<button class="banner-link" data-jump="${w.action}">${escHtml(w.actionLabel)}</button>` : ""
        }</div>`
      )
      .join("");
    host.className = `smart-banner mb-10 ${isDanger ? "danger" : ""}`;
    host.innerHTML = html;
    host.querySelectorAll("[data-jump]").forEach((b) => (b.onclick = () => switchTab(b.dataset.jump)));
    if (simpleHost) {
      simpleHost.className = `smart-banner simple-banner ${isDanger ? "danger" : ""}`;
      simpleHost.innerHTML = html;
      simpleHost.querySelectorAll("[data-jump]").forEach((b) => {
        b.onclick = () => {
          const target = b.dataset.jump;
          setUiMode("advanced");
          setTimeout(() => switchTab(target), 60);
        };
      });
    }
  }

  function updateMacroDuration() {
    if (!state.config) return;
    const evs = state.config.active_macro.events || [];
    const totalMs = evs.reduce((sum, ev) => sum + (Number(ev.delay_ms) || 0), 0);
    const spd = Math.max(0.1, Number(state.config.active_macro.speed) || 1);
    $("macroDurationEst").textContent = `Total: ${fmtTime(totalMs / 1000 / spd)} @ ${spd}×`;
  }

  function updateSeqDuration() {
    if (!state.config) return;
    const seq = state.config.sequence;
    const ms = seq.steps
      .filter((s) => s.enabled)
      .reduce((acc, s) => {
        const d = (Number(s.delay_after_ms) + Math.max(Number(s.delay_after_ms), Number(s.delay_max_ms))) / 2;
        const m = s.kind !== "wait" && s.kind !== "key_press" && s.kind !== "type_text" && s.movement_style !== "instant" ? Number(s.move_duration_ms) || 0 : 0;
        return acc + (d + m) * Math.max(1, Number(s.repeat) || 1);
      }, 0) + (Number(seq.loop_delay_ms) || 0);
    $("seqDurationEst").textContent = `Loop est: ${fmtTime(ms / 1000)}`;
  }

  function updateComputedInterval() {
    if (!state.config) return;
    const cps = Math.max(0.01, Number(state.config.clicker.target_cps) || 1);
    const ms = 1000 / cps;
    const us = Math.round(ms * 1000);
    $("intervalComputed").textContent = `Interval: ${ms >= 1 ? ms.toFixed(2) : ms.toFixed(3)} ms (${us.toLocaleString()} µs)`;
  }

  // =========================================================================
  // CLICKER INPUT BINDINGS
  // =========================================================================
  $("intervalModeSeg").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !state.config) return;
    state.config.clicker.interval_mode = b.dataset.val;
    renderAll();
    scheduleSave();
  });

  $("targetCps").oninput = (e) => {
    const v = Math.max(0.01, Math.min(10000, parseFloat(e.target.value) || 1));
    state.config.clicker.target_cps = v;
    $("targetCpsSlider").value = Math.min(120, Math.max(1, v));
    $("simpleCpsInput").value = v;
    $("simpleCpsSlider").value = Math.min(100, Math.max(1, v));
    updateComputedInterval();
    updateSimpleDynamicText();
    updateClickerSummary();
    updateSmartBanner();
    scheduleSave();
  };
  $("targetCpsSlider").oninput = (e) => {
    const v = parseFloat(e.target.value) || 1;
    state.config.clicker.target_cps = v;
    $("targetCps").value = v;
    $("simpleCpsInput").value = v;
    $("simpleCpsSlider").value = Math.min(100, Math.max(1, v));
    updateComputedInterval();
    updateSimpleDynamicText();
    updateClickerSummary();
    updateSmartBanner();
    scheduleSave();
  };
  document.querySelectorAll(".preset-chips .chip").forEach((ch) => {
    ch.onclick = () => {
      const v = parseFloat(ch.dataset.cps);
      state.config.clicker.interval_mode = "cps";
      state.config.clicker.target_cps = v;
      renderAll();
      scheduleSave();
    };
  });

  // Simple Mode bindings
  $("simpleSpeedMode").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !state.config) return;
    state.config.clicker.interval_mode = b.dataset.val;
    renderAll();
    scheduleSave();
  });
  $("simpleCpsInput").oninput = (e) => {
    if (!state.config) return;
    const v = Math.max(0.1, Math.min(10000, parseFloat(e.target.value) || 1));
    state.config.clicker.target_cps = v;
    $("simpleCpsSlider").value = Math.min(100, Math.max(1, v));
    $("targetCps").value = v;
    $("targetCpsSlider").value = Math.min(120, Math.max(1, v));
    updateComputedInterval();
    updateSimpleDynamicText();
    updateClickerSummary();
    updateSmartBanner();
    scheduleSave();
  };
  $("simpleCpsSlider").oninput = (e) => {
    if (!state.config) return;
    const v = parseFloat(e.target.value) || 1;
    state.config.clicker.target_cps = v;
    $("simpleCpsInput").value = v;
    $("targetCps").value = v;
    $("targetCpsSlider").value = Math.min(120, Math.max(1, v));
    updateComputedInterval();
    updateSimpleDynamicText();
    updateClickerSummary();
    updateSmartBanner();
    scheduleSave();
  };
  ["simpleMin", "simpleSec", "simpleMs"].forEach((id) => {
    $(id).oninput = (e) => {
      if (!state.config) return;
      const val = Math.max(0, parseInt(e.target.value, 10) || 0);
      state.config.clicker.hours = 0;
      state.config.clicker.microseconds = 0;
      if (id === "simpleMin") state.config.clicker.minutes = val;
      if (id === "simpleSec") state.config.clicker.seconds = val;
      if (id === "simpleMs") state.config.clicker.milliseconds = val;
      $("intHours").value = 0;
      $("intMinutes").value = state.config.clicker.minutes;
      $("intSeconds").value = state.config.clicker.seconds;
      $("intMs").value = state.config.clicker.milliseconds;
      $("intUs").value = 0;
      updateClickerSummary();
      updateSmartBanner();
      scheduleSave();
    };
  });
  $("simpleButton").onchange = (e) => {
    if (!state.config) return;
    state.config.clicker.button = e.target.value;
    $("mouseButton").value = e.target.value;
    updateClickerSummary();
    scheduleSave();
  };
  $("simpleClickType").onchange = (e) => {
    if (!state.config) return;
    state.config.clicker.click_type = e.target.value;
    $("clickType").value = e.target.value;
    applyFieldStates();
    updateClickerSummary();
    updateSmartBanner();
    scheduleSave();
  };
  $("simpleRepeatSeg").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !state.config) return;
    state.config.clicker.repeat_mode = b.dataset.val;
    renderAll();
    scheduleSave();
  });
  $("simpleRepeatCount").oninput = (e) => {
    if (!state.config) return;
    const v = Math.max(1, parseInt(e.target.value, 10) || 1);
    state.config.clicker.repeat_count = v;
    $("repeatCount").value = v;
    updateClickerSummary();
    scheduleSave();
  };
  $("simpleLocSeg").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !state.config) return;
    state.config.clicker.location_mode = b.dataset.val;
    renderAll();
    scheduleSave();
  });
  $("btnSimplePick").onclick = () => ipc("pick_point", { purpose: "fixed_point", is_region: false });
  $("btnSimpleHotkey").onclick = () => {
    if (state.capturingTarget === "toggle_start_stop") {
      state.capturingTarget = null;
      ipc("cancel_capture_hotkey");
    } else {
      state.capturingTarget = "toggle_start_stop";
      ipc("capture_hotkey", { target: "toggle_start_stop" });
    }
    updateSimpleDynamicText();
  };
  $("simpleActMode").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !state.config) return;
    state.config.hotkeys.activation_mode = b.dataset.val;
    setActiveSeg($("simpleActMode"), b.dataset.val);
    setActiveSeg($("hotkeyActMode"), b.dataset.val);
    scheduleSave();
  });

  const bindNum = (id, setter) => {
    $(id).oninput = (e) => {
      if (!state.config) return;
      setter(parseFloat(e.target.value) || 0);
      updateClickerSummary();
      updateSmartBanner();
      updateMacroDuration();
      updateSeqDuration();
      scheduleSave();
    };
  };
  const bindInt = (id, setter) => {
    $(id).oninput = (e) => {
      if (!state.config) return;
      setter(parseInt(e.target.value, 10) || 0);
      updateClickerSummary();
      updateSmartBanner();
      updateSeqDuration();
      scheduleSave();
    };
  };
  const bindCheck = (id, setter) => {
    $(id).onchange = (e) => {
      if (!state.config) return;
      setter(!!e.target.checked);
      applyFieldStates();
      updateClickerSummary();
      updateSmartBanner();
      scheduleSave();
    };
  };
  const bindVal = (id, setter) => {
    $(id).onchange = (e) => {
      if (!state.config) return;
      setter(e.target.value);
      applyFieldStates();
      updateClickerSummary();
      updateSmartBanner();
      scheduleSave();
    };
  };

  bindInt("intHours", (v) => (state.config.clicker.hours = Math.max(0, v)));
  bindInt("intMinutes", (v) => (state.config.clicker.minutes = Math.max(0, v)));
  bindInt("intSeconds", (v) => (state.config.clicker.seconds = Math.max(0, v)));
  bindInt("intMs", (v) => (state.config.clicker.milliseconds = Math.max(0, v)));
  bindInt("intUs", (v) => (state.config.clicker.microseconds = Math.max(0, v)));

  bindCheck("jitterEnabled", (v) => (state.config.clicker.jitter_enabled = v));
  bindVal("jitterDist", (v) => (state.config.clicker.jitter_distribution = v));
  bindNum("jitterPct", (v) => (state.config.clicker.jitter_percent = Math.max(0, Math.min(90, v))));
  bindNum("jitterMs", (v) => (state.config.clicker.jitter_ms = Math.max(0, v)));
  bindNum("minIntervalMs", (v) => (state.config.clicker.min_interval_ms = Math.max(0.1, v)));
  bindNum("maxIntervalMs", (v) => (state.config.clicker.max_interval_ms = Math.max(1, v)));

  bindVal("dispatchBackend", (v) => (state.config.clicker.backend = v));
  bindVal("mouseButton", (v) => (state.config.clicker.button = v));
  bindVal("clickType", (v) => (state.config.clicker.click_type = v));
  bindInt("scrollNotches", (v) => (state.config.clicker.scroll_notches = Math.max(1, v)));
  bindNum("holdDurationMs", (v) => (state.config.clicker.hold_duration_ms = Math.max(0, v)));
  bindNum("holdJitterMs", (v) => (state.config.clicker.hold_jitter_ms = Math.max(0, v)));
  bindCheck("modCtrl", (v) => (state.config.clicker.modifiers.ctrl = v));
  bindCheck("modAlt", (v) => (state.config.clicker.modifiers.alt = v));
  bindCheck("modShift", (v) => (state.config.clicker.modifiers.shift = v));
  bindCheck("modWin", (v) => (state.config.clicker.modifiers.win = v));
  bindNum("startDelaySec", (v) => (state.config.clicker.start_delay_sec = Math.max(0, v)));
  bindInt("posJitterPx", (v) => (state.config.clicker.position_jitter_px = Math.max(0, v)));

  $("locationModeCards").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !state.config) return;
    state.config.clicker.location_mode = b.dataset.val;
    renderAll();
    scheduleSave();
  });
  bindInt("fixedX", (v) => (state.config.clicker.fixed_x = v));
  bindInt("fixedY", (v) => (state.config.clicker.fixed_y = v));
  bindInt("regX", (v) => (state.config.clicker.region.x = v));
  bindInt("regY", (v) => (state.config.clicker.region.y = v));
  bindInt("regW", (v) => (state.config.clicker.region.width = Math.max(1, v)));
  bindInt("regH", (v) => (state.config.clicker.region.height = Math.max(1, v)));
  bindCheck("regGaussian", (v) => (state.config.clicker.region_gaussian = v));
  bindVal("movementStyle", (v) => (state.config.clicker.movement_style = v));
  bindInt("moveDurationMs", (v) => (state.config.clicker.move_duration_ms = Math.max(0, v)));
  bindCheck("returnCursor", (v) => (state.config.clicker.return_cursor = v));

  $("btnPickFixed").onclick = () => ipc("pick_point", { purpose: "fixed_point", is_region: false });
  $("btnPickRegion").onclick = () => ipc("pick_point", { purpose: "region", is_region: true });

  $("repeatModeCards").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !state.config) return;
    state.config.clicker.repeat_mode = b.dataset.val;
    renderAll();
    scheduleSave();
  });
  bindInt("repeatCount", (v) => (state.config.clicker.repeat_count = Math.max(1, v)));
  bindInt("repeatDurationSec", (v) => (state.config.clicker.repeat_duration_sec = Math.max(1, v)));
  bindCheck("burstEnabled", (v) => (state.config.clicker.burst_enabled = v));
  bindInt("burstCount", (v) => (state.config.clicker.burst_count = Math.max(1, v)));
  bindNum("burstCooldownMs", (v) => (state.config.clicker.burst_cooldown_ms = Math.max(1, v)));
  bindCheck("rampEnabled", (v) => (state.config.clicker.ramp_enabled = v));
  bindNum("rampStartCps", (v) => (state.config.clicker.ramp_start_cps = Math.max(0.1, v)));
  bindNum("rampEndCps", (v) => (state.config.clicker.ramp_end_cps = Math.max(0.1, v)));
  bindNum("rampDurSec", (v) => (state.config.clicker.ramp_duration_sec = Math.max(0.5, v)));

  // =========================================================================
  // SEQUENCE BUILDER
  // =========================================================================
  function newStep(overrides = {}) {
    return Object.assign(
      {
        id: uid(),
        enabled: true,
        label: "Click Point",
        kind: "click",
        button: "left",
        click_type: "single",
        use_current_cursor: false,
        x: 640,
        y: 360,
        end_x: 900,
        end_y: 360,
        window_relative: false,
        position_jitter_px: 0,
        movement_style: "bezier",
        move_duration_ms: 140,
        scroll_notches: 3,
        hold_duration_ms: 18,
        delay_after_ms: 250,
        delay_max_ms: 250,
        repeat: 1,
        modifiers: { ctrl: false, alt: false, shift: false, win: false },
        key_vk: 0,
        key_name: "",
        text: "",
        pixel_x: 640,
        pixel_y: 360,
        pixel_color_hex: "#00FF88",
        pixel_tolerance: 18,
        pixel_wait_match: true,
        pixel_timeout_ms: 10000,
        stop_on_timeout: true,
      },
      overrides
    );
  }

  $("btnSeqPins").onclick = () => $("btnTogglePins").click();
  $("btnSeqPickAdd").onclick = () => ipc("pick_point", { purpose: "seq_add", is_region: false });
  $("btnSeqAddStep").onclick = () => {
    state.config.sequence.steps.push(newStep());
    renderSequenceList();
    $("navSeqCount").textContent = state.config.sequence.steps.length;
    updateSeqDuration();
    scheduleSave();
  };
  $("btnRunSequence").onclick = () => { flushSave(); ipc("start", { mode: "sequence" }); };
  $("btnSeqClear").onclick = () => {
    if (!state.config.sequence.steps.length) return;
    confirmDialog("Clear Sequence", "Remove all steps from the current sequence?", "Clear All", () => {
      state.config.sequence.steps = [];
      renderSequenceList();
      $("navSeqCount").textContent = 0;
      updateSeqDuration();
      scheduleSave();
    });
  };
  bindVal("seqRepeatMode", (v) => {
    state.config.sequence.repeat_mode = v;
    renderAll();
  });
  bindInt("seqRepeatVal", (v) => {
    if (state.config.sequence.repeat_mode === "duration") {
      state.config.sequence.repeat_duration_sec = Math.max(1, v);
    } else {
      state.config.sequence.repeat_count = Math.max(1, v);
    }
  });
  bindNum("seqLoopDelay", (v) => (state.config.sequence.loop_delay_ms = Math.max(0, v)));
  bindNum("seqStartDelay", (v) => (state.config.sequence.start_delay_sec = Math.max(0, v)));
  bindVal("seqBackend", (v) => (state.config.sequence.backend = v));
  bindCheck("seqReturnCursor", (v) => (state.config.sequence.return_cursor = v));

  let dragIdx = null;
  function renderSequenceList() {
    const list = $("sequenceList");
    const steps = state.config.sequence.steps;
    if (!steps.length) {
      list.innerHTML = `<div class="step-empty">No steps yet. Click <strong>+ Pick Click Point</strong> to visually grab a point from your screen, or <strong>+ Add Step</strong>.</div>`;
      return;
    }
    list.innerHTML = steps
      .map((s, i) => {
        const isPos = ["click", "move", "drag", "scroll"].includes(s.kind);
        const isClick = s.kind === "click" || s.kind === "drag";
        return `
        <div class="step-card ${s.enabled ? "" : "disabled-step"}" draggable="true" data-idx="${i}">
          <div class="step-top">
            <span class="drag-handle" title="Drag to reorder">⋮⋮</span>
            <span class="step-num">${i + 1}</span>
            <input type="text" class="st-label" value="${escHtml(s.label)}" style="width:165px;font-weight:600"/>
            <select class="st-kind select-sm">
              <option value="click" ${s.kind === "click" ? "selected" : ""}>Click</option>
              <option value="move" ${s.kind === "move" ? "selected" : ""}>Move</option>
              <option value="drag" ${s.kind === "drag" ? "selected" : ""}>Drag & Drop</option>
              <option value="scroll" ${s.kind === "scroll" ? "selected" : ""}>Scroll</option>
              <option value="wait" ${s.kind === "wait" ? "selected" : ""}>Wait</option>
              <option value="key_press" ${s.kind === "key_press" ? "selected" : ""}>Key Press</option>
              <option value="type_text" ${s.kind === "type_text" ? "selected" : ""}>Type Text</option>
              <option value="wait_pixel" ${s.kind === "wait_pixel" ? "selected" : ""}>Wait Pixel</option>
            </select>
            <div style="margin-left:auto;display:flex;gap:5px;align-items:center">
              <button class="step-move-btn st-up" ${i === 0 ? "disabled" : ""} title="Move up">↑</button>
              <button class="step-move-btn st-down" ${i === steps.length - 1 ? "disabled" : ""} title="Move down">↓</button>
              <label class="switch-label"><input type="checkbox" class="st-enabled" ${s.enabled ? "checked" : ""}/><span class="sw"></span></label>
              <button class="btn-secondary-sm st-dup" title="Duplicate">Dup</button>
              <button class="btn-icon-xs st-del" title="Delete">×</button>
            </div>
          </div>
          <div class="step-fields">
            ${
              isClick
                ? `<div class="field"><label>Button</label>
                    <select class="st-btn select-sm">
                      <option value="left" ${s.button === "left" ? "selected" : ""}>Left</option>
                      <option value="right" ${s.button === "right" ? "selected" : ""}>Right</option>
                      <option value="middle" ${s.button === "middle" ? "selected" : ""}>Middle</option>
                      <option value="x1" ${s.button === "x1" ? "selected" : ""}>X1</option>
                      <option value="x2" ${s.button === "x2" ? "selected" : ""}>X2</option>
                    </select></div>`
                : ""
            }
            ${
              s.kind === "click"
                ? `<div class="field"><label>Type</label>
                    <select class="st-ctype select-sm">
                      <option value="single" ${s.click_type === "single" ? "selected" : ""}>Single</option>
                      <option value="double" ${s.click_type === "double" ? "selected" : ""}>Double</option>
                      <option value="triple" ${s.click_type === "triple" ? "selected" : ""}>Triple</option>
                      <option value="hold" ${s.click_type === "hold" ? "selected" : ""}>Hold</option>
                      <option value="release" ${s.click_type === "release" ? "selected" : ""}>Release</option>
                    </select></div>`
                : ""
            }
            ${
              isPos
                ? `<div class="field"><label>X</label><input type="number" class="st-x mono" value="${s.x}" ${s.use_current_cursor ? "disabled" : ""}/></div>
                   <div class="field"><label>Y</label><input type="number" class="st-y mono" value="${s.y}" ${s.use_current_cursor ? "disabled" : ""}/></div>
                   <button class="btn-secondary-sm st-pick" style="height:29px" ${s.use_current_cursor ? "disabled" : ""}>Pick</button>
                   <div class="field"><label>Motion</label>
                     <select class="st-move select-sm">
                       <option value="bezier" ${s.movement_style === "bezier" ? "selected" : ""}>Bézier</option>
                       <option value="linear" ${s.movement_style === "linear" ? "selected" : ""}>Linear</option>
                       <option value="instant" ${s.movement_style === "instant" ? "selected" : ""}>Instant</option>
                     </select></div>
                   <label class="switch-label" style="height:29px" title="Click wherever the cursor is"><input type="checkbox" class="st-cur" ${s.use_current_cursor ? "checked" : ""}/><span class="sw"></span>Cursor</label>
                   <label class="switch-label" style="height:29px" title="Coordinates relative to target window"><input type="checkbox" class="st-rel" ${s.window_relative ? "checked" : ""}/><span class="sw"></span>Rel</label>`
                : ""
            }
            ${
              s.kind === "drag"
                ? `<div class="field"><label>End X</label><input type="number" class="st-ex mono" value="${s.end_x}"/></div>
                   <div class="field"><label>End Y</label><input type="number" class="st-ey mono" value="${s.end_y}"/></div>
                   <button class="btn-secondary-sm st-pick-end" style="height:29px">Pick End</button>`
                : ""
            }
            ${
              s.kind === "scroll"
                ? `<div class="field"><label>Dir</label>
                    <select class="st-ctype select-sm">
                      <option value="scroll_down" ${s.click_type === "scroll_down" ? "selected" : ""}>Down</option>
                      <option value="scroll_up" ${s.click_type === "scroll_up" ? "selected" : ""}>Up</option>
                      <option value="scroll_left" ${s.click_type === "scroll_left" ? "selected" : ""}>Left</option>
                      <option value="scroll_right" ${s.click_type === "scroll_right" ? "selected" : ""}>Right</option>
                    </select></div>
                   <div class="field"><label>Notches</label><input type="number" class="st-notches mono" min="1" value="${s.scroll_notches}"/></div>`
                : ""
            }
            ${
              s.kind === "key_press"
                ? `<div class="field"><label>Key</label><button class="hk-btn st-pick-key" style="min-width:96px;padding:5px 8px">${escHtml(s.key_name || "Bind Key…")}</button></div>`
                : ""
            }
            ${
              s.kind === "type_text"
                ? `<div class="field flex-1" style="min-width:200px"><label>Text to Type (Unicode)</label><input type="text" class="st-text" value="${escHtml(s.text)}"/></div>`
                : ""
            }
            ${
              s.kind === "wait_pixel"
                ? `<div class="field"><label>Mode</label>
                    <select class="st-pmode select-sm">
                      <option value="match" ${s.pixel_wait_match ? "selected" : ""}>Wait Match</option>
                      <option value="diff" ${!s.pixel_wait_match ? "selected" : ""}>Wait Differ</option>
                    </select></div>
                   <div class="field"><label>X</label><input type="number" class="st-px mono" value="${s.pixel_x}"/></div>
                   <div class="field"><label>Y</label><input type="number" class="st-py mono" value="${s.pixel_y}"/></div>
                   <div class="field"><label>Color</label><div class="row-gap"><span class="px-dot-swatch" style="background:${escHtml(s.pixel_color_hex)}"></span><input type="text" class="st-pcol mono" style="width:76px" value="${escHtml(s.pixel_color_hex)}"/></div></div>
                   <div class="field"><label>Tol</label><input type="number" class="st-ptol mono" style="width:52px" value="${s.pixel_tolerance}"/></div>
                   <div class="field"><label>Timeout ms</label><input type="number" class="st-ptout mono" style="width:78px" value="${s.pixel_timeout_ms}"/></div>
                   <label class="switch-label" style="height:29px" title="Stop sequence if pixel times out"><input type="checkbox" class="st-pstop" ${s.stop_on_timeout ? "checked" : ""}/><span class="sw"></span>Stop</label>
                   <button class="btn-secondary-sm st-pick-px" style="height:29px">Pick</button>`
                : ""
            }
            <div class="field"><label>Delay ms</label><input type="number" class="st-dmin mono" min="0" value="${s.delay_after_ms}"/></div>
            <div class="field"><label>Max ms</label><input type="number" class="st-dmax mono" min="0" value="${s.delay_max_ms}"/></div>
            <div class="field"><label>Repeat</label><input type="number" class="st-rep mono" min="1" style="width:58px" value="${s.repeat}"/></div>
          </div>
        </div>`;
      })
      .join("");

    list.querySelectorAll(".step-card").forEach((card) => {
      const idx = parseInt(card.dataset.idx, 10);
      const s = state.config.sequence.steps[idx];

      card.addEventListener("dragstart", () => { dragIdx = idx; });
      card.addEventListener("dragover", (e) => { e.preventDefault(); card.classList.add("drag-over"); });
      card.addEventListener("dragleave", () => card.classList.remove("drag-over"));
      card.addEventListener("drop", (e) => {
        e.preventDefault();
        card.classList.remove("drag-over");
        if (dragIdx === null || dragIdx === idx) return;
        const arr = state.config.sequence.steps;
        const [moved] = arr.splice(dragIdx, 1);
        arr.splice(idx, 0, moved);
        dragIdx = null;
        renderSequenceList();
        scheduleSave();
      });

      const q = (sel) => card.querySelector(sel);
      q(".st-label").oninput = (e) => { s.label = e.target.value; scheduleSave(); };
      q(".st-kind").onchange = (e) => { s.kind = e.target.value; renderSequenceList(); updateSeqDuration(); scheduleSave(); };
      q(".st-enabled").onchange = (e) => { s.enabled = e.target.checked; renderSequenceList(); updateSeqDuration(); scheduleSave(); };
      q(".st-up").onclick = () => {
        if (idx === 0) return;
        const arr = state.config.sequence.steps;
        [arr[idx - 1], arr[idx]] = [arr[idx], arr[idx - 1]];
        renderSequenceList();
        scheduleSave();
      };
      q(".st-down").onclick = () => {
        const arr = state.config.sequence.steps;
        if (idx >= arr.length - 1) return;
        [arr[idx + 1], arr[idx]] = [arr[idx], arr[idx + 1]];
        renderSequenceList();
        scheduleSave();
      };
      q(".st-dup").onclick = () => {
        const copy = JSON.parse(JSON.stringify(s));
        copy.id = uid();
        copy.label += " (copy)";
        state.config.sequence.steps.splice(idx + 1, 0, copy);
        $("navSeqCount").textContent = state.config.sequence.steps.length;
        renderSequenceList();
        updateSeqDuration();
        scheduleSave();
      };
      q(".st-del").onclick = () => {
        state.config.sequence.steps.splice(idx, 1);
        $("navSeqCount").textContent = state.config.sequence.steps.length;
        renderSequenceList();
        updateSeqDuration();
        scheduleSave();
      };
      if (q(".st-btn")) q(".st-btn").onchange = (e) => { s.button = e.target.value; scheduleSave(); };
      if (q(".st-ctype")) q(".st-ctype").onchange = (e) => { s.click_type = e.target.value; scheduleSave(); };
      if (q(".st-x")) q(".st-x").oninput = (e) => { s.x = parseInt(e.target.value, 10) || 0; scheduleSave(); };
      if (q(".st-y")) q(".st-y").oninput = (e) => { s.y = parseInt(e.target.value, 10) || 0; scheduleSave(); };
      if (q(".st-pick")) q(".st-pick").onclick = () => ipc("pick_point", { purpose: `seq_step:${idx}`, is_region: false });
      if (q(".st-move")) q(".st-move").onchange = (e) => { s.movement_style = e.target.value; updateSeqDuration(); scheduleSave(); };
      if (q(".st-cur")) q(".st-cur").onchange = (e) => { s.use_current_cursor = e.target.checked; renderSequenceList(); scheduleSave(); };
      if (q(".st-rel")) q(".st-rel").onchange = (e) => { s.window_relative = e.target.checked; scheduleSave(); };
      if (q(".st-ex")) q(".st-ex").oninput = (e) => { s.end_x = parseInt(e.target.value, 10) || 0; scheduleSave(); };
      if (q(".st-ey")) q(".st-ey").oninput = (e) => { s.end_y = parseInt(e.target.value, 10) || 0; scheduleSave(); };
      if (q(".st-pick-end")) q(".st-pick-end").onclick = () => ipc("pick_point", { purpose: `seq_end:${idx}`, is_region: false });
      if (q(".st-notches")) q(".st-notches").oninput = (e) => { s.scroll_notches = Math.max(1, parseInt(e.target.value, 10) || 1); scheduleSave(); };
      if (q(".st-text")) q(".st-text").oninput = (e) => { s.text = e.target.value; scheduleSave(); };
      if (q(".st-pmode")) q(".st-pmode").onchange = (e) => { s.pixel_wait_match = e.target.value === "match"; scheduleSave(); };
      if (q(".st-pstop")) q(".st-pstop").onchange = (e) => { s.stop_on_timeout = e.target.checked; scheduleSave(); };
      if (q(".st-px")) q(".st-px").oninput = (e) => { s.pixel_x = parseInt(e.target.value, 10) || 0; scheduleSave(); };
      if (q(".st-py")) q(".st-py").oninput = (e) => { s.pixel_y = parseInt(e.target.value, 10) || 0; scheduleSave(); };
      if (q(".st-pcol")) q(".st-pcol").oninput = (e) => {
        s.pixel_color_hex = e.target.value;
        const sw = q(".px-dot-swatch");
        if (sw) sw.style.background = e.target.value;
        scheduleSave();
      };
      if (q(".st-ptol")) q(".st-ptol").oninput = (e) => { s.pixel_tolerance = parseInt(e.target.value, 10) || 0; scheduleSave(); };
      if (q(".st-ptout")) q(".st-ptout").oninput = (e) => { s.pixel_timeout_ms = Math.max(100, parseInt(e.target.value, 10) || 1000); scheduleSave(); };
      if (q(".st-pick-px")) q(".st-pick-px").onclick = () => ipc("pick_point", { purpose: `seq_px:${idx}`, is_region: false });
      if (q(".st-pick-key")) q(".st-pick-key").onclick = () => {
        q(".st-pick-key").textContent = "Press key…";
        q(".st-pick-key").classList.add("capturing");
        ipc("capture_hotkey", { target: `seq_key:${idx}` });
      };
      if (q(".st-dmin")) q(".st-dmin").oninput = (e) => { s.delay_after_ms = Math.max(0, parseFloat(e.target.value) || 0); updateSeqDuration(); scheduleSave(); };
      if (q(".st-dmax")) q(".st-dmax").oninput = (e) => { s.delay_max_ms = Math.max(0, parseFloat(e.target.value) || 0); updateSeqDuration(); scheduleSave(); };
      if (q(".st-rep")) q(".st-rep").oninput = (e) => { s.repeat = Math.max(1, parseInt(e.target.value, 10) || 1); updateSeqDuration(); scheduleSave(); };
    });
  }

  // =========================================================================
  // MACROS
  // =========================================================================
  $("btnMacroRecord").onclick = () => { flushSave(); ipc("toggle_record"); };
  $("btnMacroPlay").onclick = () => { flushSave(); ipc("start", { mode: "macro" }); };
  bindCheck("recClicks", (v) => (state.config.macro_options.record_mouse_clicks = v));
  bindCheck("recWheel", (v) => (state.config.macro_options.record_mouse_wheel = v));
  bindCheck("recKeyboard", (v) => (state.config.macro_options.record_keyboard = v));
  bindCheck("recMoves", (v) => (state.config.macro_options.record_mouse_moves = v));
  bindInt("recMoveDist", (v) => (state.config.macro_options.move_min_distance_px = Math.max(2, v)));
  bindInt("recMoveMs", (v) => (state.config.macro_options.move_min_interval_ms = Math.max(5, v)));

  $("macroName").oninput = (e) => { state.config.active_macro.name = e.target.value; scheduleSave(); };
  bindNum("macroSpeed", (v) => (state.config.active_macro.speed = Math.max(0.1, Math.min(20, v))));
  bindNum("macroJitter", (v) => (state.config.active_macro.jitter_percent = Math.max(0, Math.min(60, v))));
  bindVal("macroRepeatMode", (v) => { state.config.active_macro.repeat_mode = v; renderAll(); });
  bindInt("macroRepeatVal", (v) => {
    if (state.config.active_macro.repeat_mode === "duration") {
      state.config.active_macro.repeat_duration_sec = Math.max(1, v);
    } else {
      state.config.active_macro.repeat_count = Math.max(1, v);
    }
  });
  bindNum("macroLoopPause", (v) => (state.config.active_macro.loop_pause_ms = Math.max(0, v)));

  $("btnMacroSave").onclick = () => {
    if (!state.config.active_macro.events.length) {
      toast("Record some events before saving.", "error");
      return;
    }
    flushSave();
    ipc("save_macro", state.config.active_macro);
    toast(`Saved macro '${state.config.active_macro.name}'`);
  };
  $("btnMacroToSeq").onclick = () => {
    if (!state.config.active_macro.events.length) return toast("Macro is empty.", "error");
    ipc("convert_macro_to_sequence");
    switchTab("sequence");
  };
  $("btnMacroClear").onclick = () => {
    if (!state.config.active_macro.events.length) return;
    confirmDialog("Clear Macro", "Remove all recorded events from the active macro?", "Clear", () => {
      state.config.active_macro.events = [];
      renderAll();
      scheduleSave();
    });
  };
  $("btnMacroExport").onclick = () => {
    const jsonStr = JSON.stringify(state.config.active_macro, null, 2);
    const fname = `${(state.config.active_macro.name || "macro").replace(/[^a-z0-9_-]+/gi, "_")}.json`;
    openModal(
      "Export Macro JSON",
      `<textarea id="expArea" readonly>${escHtml(jsonStr)}</textarea>
       <div class="btn-row mt-10"><button class="btn-secondary-sm" id="btnDlMacro">Download .json</button></div>`,
      "Copy to Clipboard",
      () => {
        navigator.clipboard && navigator.clipboard.writeText(jsonStr);
        toast("Macro JSON copied to clipboard");
      }
    );
    const dl = $("btnDlMacro");
    if (dl) dl.onclick = () => downloadJsonFile(fname, jsonStr);
  };
  $("btnMacroImport").onclick = () => {
    openModal("Import Macro JSON", `<textarea id="impArea" placeholder="Paste macro JSON here…"></textarea>`, "Import", () => {
      const val = $("impArea").value.trim();
      if (val) ipc("import_macro_json", { json: val });
    });
  };

  function renderMacroEvents() {
    const wrap = $("macroEventsTable");
    const evs = state.config.active_macro.events;
    if (!evs.length) {
      wrap.innerHTML = `<div class="step-empty" style="padding:26px">Press <strong>Record (${escHtml(state.config.hotkeys.record_macro.display)})</strong> anywhere on your desktop to capture mouse clicks, wheel scrolls, and keystrokes.</div>`;
      return;
    }
    const maxShow = Math.min(evs.length, 300);
    const rows = evs
      .slice(0, maxShow)
      .map((ev, i) => {
        const detail =
          ev.kind === "key_down" || ev.kind === "key_up"
            ? escHtml(ev.key_name || `VK_${ev.vk}`)
            : ev.kind === "wheel"
            ? `Δ ${ev.delta}`
            : `${ev.button ? ev.button + " " : ""}(${ev.x}, ${ev.y})`;
        return `<tr data-ev="${i}">
          <td class="mono muted">${i + 1}</td>
          <td><span class="ev-kind">${ev.kind}</span></td>
          <td class="mono">${detail}</td>
          <td><input type="number" class="ev-delay mono" data-i="${i}" style="width:74px;padding:3px 5px" value="${ev.delay_ms}"/></td>
          <td><button class="btn-icon-xs ev-del" data-i="${i}">×</button></td>
        </tr>`;
      })
      .join("");
    wrap.innerHTML = `<table class="ev-table"><thead><tr><th>#</th><th>Event</th><th>Details</th><th>Delay (ms)</th><th></th></tr></thead><tbody>${rows}</tbody></table>${
      evs.length > maxShow ? `<div class="hint mt-8" style="text-align:center">Showing first ${maxShow} of ${evs.length} events</div>` : ""
    }`;
    wrap.querySelectorAll(".ev-delay").forEach((inp) => {
      inp.oninput = (e) => {
        const i = parseInt(inp.dataset.i, 10);
        state.config.active_macro.events[i].delay_ms = Math.max(0, parseFloat(e.target.value) || 0);
        updateMacroDuration();
        scheduleSave();
      };
    });
    wrap.querySelectorAll(".ev-del").forEach((b) => {
      b.onclick = () => {
        const i = parseInt(b.dataset.i, 10);
        state.config.active_macro.events.splice(i, 1);
        renderAll();
        scheduleSave();
      };
    });
  }

  function renderMacroLibrary() {
    const host = $("macroLibraryList");
    if (!state.macros.length) {
      host.innerHTML = `<div class="hint" style="padding:18px;text-align:center">No saved macros yet.</div>`;
      return;
    }
    host.innerHTML = state.macros
      .map(
        (m) => `<div class="lib-item">
          <div>
            <div class="lib-name">${escHtml(m.name)}</div>
            <div class="hint mono">${(m.events || []).length} events · ${m.speed}×</div>
          </div>
          <div class="btn-row">
            <button class="btn-secondary-sm" data-mload="${escHtml(m.id)}">Load</button>
            <button class="btn-icon-xs" data-mdel="${escHtml(m.id)}">×</button>
          </div>
        </div>`
      )
      .join("");
    host.querySelectorAll("[data-mload]").forEach((b) => (b.onclick = () => ipc("load_macro", { id: b.dataset.mload })));
    host.querySelectorAll("[data-mdel]").forEach((b) => (b.onclick = () => {
      confirmDialog("Delete Macro", "Permanently delete this saved macro from your library?", "Delete", () => {
        ipc("delete_macro", { id: b.dataset.mdel });
        toast("Macro deleted");
      });
    }));
  }

  // =========================================================================
  // TRIGGERS
  // =========================================================================
  function renderWindowsSelect() {
    const sel = $("winSelect");
    const curHwnd = state.config?.triggers.window.hwnd || 0;
    const opts = [`<option value="0">— Select a window —</option>`];
    state.windows.forEach((w) => {
      const label = `${w.title.slice(0, 48)} (${w.process_name || "PID " + w.pid})`;
      opts.push(`<option value="${w.hwnd}" ${w.hwnd === curHwnd ? "selected" : ""}>${escHtml(label)}</option>`);
    });
    sel.innerHTML = opts.join("");
  }

  $("btnWinRefresh").onclick = () => ipc("list_windows");
  $("btnWinFocus").onclick = () => {
    const h = Number(state.config?.triggers.window.hwnd) || 0;
    if (!h) return toast("Select a target window first", "error");
    ipc("focus_window", { hwnd: h });
  };
  $("btnWinPick").onclick = () => ipc("pick_point", { purpose: "target_window", is_region: false });
  $("winSelect").onchange = (e) => {
    const h = Number(e.target.value) || 0;
    const w = state.windows.find((x) => x.hwnd === h);
    state.config.triggers.window.hwnd = h;
    state.config.triggers.window.title = w ? w.title : "";
    state.config.triggers.window.process_name = w ? w.process_name : "";
    if (h > 0) state.config.triggers.window.enabled = true;
    renderAll();
    scheduleSave();
  };
  bindCheck("winEnabled", (v) => (state.config.triggers.window.enabled = v));
  $("winFilter").oninput = (e) => { state.config.triggers.window.title_filter = e.target.value; scheduleSave(); };
  bindCheck("winClientRel", (v) => (state.config.triggers.window.client_relative = v));
  bindCheck("winPauseUnfocused", (v) => (state.config.triggers.window.pause_when_unfocused = v));
  bindCheck("winStopClosed", (v) => (state.config.triggers.window.stop_when_closed = v));

  $("btnPickPixel").onclick = () => ipc("pick_point", { purpose: "pixel_trigger", is_region: false });
  $("btnSamplePixelNow").onclick = () => {
    ipc("probe_pixel_now", { x: state.config.triggers.pixel.x, y: state.config.triggers.pixel.y });
  };
  bindVal("pixelMode", (v) => (state.config.triggers.pixel.mode = v));
  bindInt("pxX", (v) => (state.config.triggers.pixel.x = v));
  bindInt("pxY", (v) => (state.config.triggers.pixel.y = v));
  bindInt("pxPoll", (v) => (state.config.triggers.pixel.poll_interval_ms = Math.max(10, v)));
  $("pxColorPicker").oninput = (e) => {
    const hex = e.target.value.toUpperCase();
    state.config.triggers.pixel.target_color_hex = hex;
    $("pxColorHex").value = hex;
    scheduleSave();
  };
  $("pxColorHex").oninput = (e) => {
    const v = e.target.value.trim();
    state.config.triggers.pixel.target_color_hex = v;
    if (/^#[0-9a-f]{6}$/i.test(v)) $("pxColorPicker").value = v.toLowerCase();
    scheduleSave();
  };
  $("pxTol").oninput = (e) => {
    const v = parseInt(e.target.value, 10) || 0;
    state.config.triggers.pixel.tolerance = v;
    $("pxTolLabel").textContent = v;
    scheduleSave();
  };
  bindCheck("idleEnabled", (v) => (state.config.triggers.idle_start_enabled = v));
  bindInt("idleSeconds", (v) => (state.config.triggers.idle_start_seconds = Math.max(1, v)));
  bindCheck("movePauseEnabled", (v) => (state.config.triggers.auto_pause_on_mouse_move = v));
  bindInt("movePausePx", (v) => (state.config.triggers.mouse_move_threshold_px = Math.max(5, v)));
  bindNum("movePauseResume", (v) => (state.config.triggers.mouse_move_resume_sec = Math.max(0.5, v)));
  bindCheck("schedEnabled", (v) => (state.config.triggers.schedule_enabled = v));
  $("schedStart").onchange = (e) => { state.config.triggers.schedule_start_time = e.target.value; scheduleSave(); };
  bindCheck("schedStopEnabled", (v) => (state.config.triggers.schedule_stop_enabled = v));
  $("schedStop").onchange = (e) => { state.config.triggers.schedule_stop_time = e.target.value; scheduleSave(); };

  // =========================================================================
  // HOTKEYS
  // =========================================================================
  const HK_DEFS = [
    { key: "toggle_start_stop", i18n: "hk_d_toggle" },
    { key: "pause_resume", i18n: "hk_d_pause" },
    { key: "panic_stop", i18n: "hk_d_panic" },
    { key: "record_macro", i18n: "hk_d_record" },
    { key: "play_macro", i18n: "hk_d_play" },
    { key: "pick_position", i18n: "hk_d_pick" },
    { key: "toggle_hud", i18n: "hk_d_hud" },
  ];

  function renderHotkeys() {
    const hk = state.config.hotkeys;
    const conflicts = findHotkeyConflicts();
    $("hotkeyGrid").innerHTML = HK_DEFS.map((d) => {
      const b = hk[d.key];
      const cap = state.capturingTarget === d.key;
      const isConflict = conflicts.has(d.key);
      const pair = tr(d.i18n);
      const title = Array.isArray(pair) ? pair[0] : d.key;
      const desc = Array.isArray(pair) ? pair[1] : "";
      const unbound = tr("hk_unbound");
      const btnText = cap ? tr("hk_capture_prompt") : escHtml(b?.display || unbound);
      return `<div class="hk-card ${isConflict ? "conflict" : ""}">
        <div>
          <div class="hk-title">${escHtml(title)}${isConflict ? `<span class="hk-conflict-tag">${escHtml(tr("hk_conflict"))}</span>` : ""}</div>
          <div class="hk-desc">${escHtml(desc)}</div>
        </div>
        <button class="hk-btn ${cap ? "capturing" : ""}" data-hk="${d.key}">${btnText}</button>
      </div>`;
    }).join("");
    $("hotkeyGrid").querySelectorAll(".hk-btn").forEach((btn) => {
      btn.onclick = () => {
        const target = btn.dataset.hk;
        if (state.capturingTarget === target) {
          state.capturingTarget = null;
          ipc("cancel_capture_hotkey");
        } else {
          state.capturingTarget = target;
          ipc("capture_hotkey", { target });
        }
        renderHotkeys();
      };
    });
  }

  $("hotkeyActMode").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !state.config) return;
    state.config.hotkeys.activation_mode = b.dataset.val;
    setActiveSeg($("hotkeyActMode"), b.dataset.val);
    scheduleSave();
  });
  bindCheck("suppressHotkey", (v) => (state.config.hotkeys.suppress_hotkey_key = v));
  $("btnResetHotkeys").onclick = () => { ipc("reset_hotkeys"); toast("Hotkeys reset to defaults"); };

  // =========================================================================
  // PROFILES
  // =========================================================================
  function renderProfiles() {
    const sel = $("profileQuickSelect");
    const activeId = state.config?.active_profile_id;
    sel.innerHTML = state.profiles
      .map((p) => `<option value="${escHtml(p.id)}" ${p.id === activeId ? "selected" : ""}>${escHtml(p.name)}</option>`)
      .join("");

    const grid = $("profileGrid");
    grid.innerHTML = state.profiles
      .map((p) => {
        const isAct = p.id === activeId;
        const speedTag =
          p.mode === "sequence"
            ? `${(p.sequence?.steps || []).length} steps`
            : p.clicker.interval_mode === "cps"
            ? `${p.clicker.target_cps} CPS`
            : `${p.clicker.seconds}s ${p.clicker.milliseconds}ms`;
        return `<div class="profile-card ${isAct ? "active" : ""}">
          <div class="row-between">
            <strong style="font-size:13.5px">${escHtml(p.name)}</strong>
            ${p.is_builtin ? `<span class="tag">Preset</span>` : `<span class="tag accent">Custom</span>`}
          </div>
          <div class="hint">${escHtml(p.description || "")}</div>
          <div class="prof-meta">
            <span class="tag">${p.mode}</span>
            <span class="tag">${speedTag}</span>
            ${p.clicker.jitter_enabled ? `<span class="tag">Humanized</span>` : ""}
            ${p.clicker.burst_enabled ? `<span class="tag">Burst</span>` : ""}
          </div>
          <div class="btn-row" style="margin-top:auto;padding-top:4px">
            <button class="btn-primary-sm" data-pload="${escHtml(p.id)}">${isAct ? "Active" : "Load"}</button>
            ${!p.is_builtin ? `<button class="btn-secondary-sm" data-pupdate="${escHtml(p.id)}" data-pname="${escHtml(p.name)}" data-pdesc="${escHtml(p.description)}">Update</button>` : ""}
            ${!p.is_builtin ? `<button class="btn-ghost-danger" data-pdel="${escHtml(p.id)}">Delete</button>` : ""}
          </div>
        </div>`;
      })
      .join("");

    grid.querySelectorAll("[data-pload]").forEach((b) => (b.onclick = () => {
      ipc("load_profile", { id: b.dataset.pload });
      toast("Profile loaded");
    }));
    grid.querySelectorAll("[data-pupdate]").forEach((b) => (b.onclick = () => {
      flushSave();
      ipc("save_profile", { id: b.dataset.pupdate, name: b.dataset.pname, description: b.dataset.pdesc });
      toast(`Updated '${b.dataset.pname}'`);
    }));
    grid.querySelectorAll("[data-pdel]").forEach((b) => (b.onclick = () => {
      confirmDialog("Delete Profile", "Permanently delete this custom profile?", "Delete", () => {
        ipc("delete_profile", { id: b.dataset.pdel });
        toast("Profile deleted");
      });
    }));
  }

  $("btnProfileSaveNew").onclick = () => {
    openModal(
      "Save Current as Profile",
      `<div class="field mb-10"><label>Profile Name</label><input type="text" id="profNameInp" placeholder="e.g. Farming Loop"/></div>
       <div class="field"><label>Description</label><input type="text" id="profDescInp" placeholder="Short note about this setup"/></div>`,
      "Save Profile",
      () => {
        flushSave();
        const name = $("profNameInp").value.trim() || "Custom Profile";
        const description = $("profDescInp").value.trim();
        ipc("save_profile", { name, description });
        toast(`Saved profile '${name}'`);
      }
    );
  };
  $("btnProfileExport").onclick = () => {
    const meta = state.profiles.find((p) => p.id === state.config.active_profile_id);
    const liveExport = {
      name: meta ? meta.name : "PulseClick Export",
      description: meta ? meta.description : "Exported live configuration",
      mode: state.config.mode,
      clicker: state.config.clicker,
      sequence: state.config.sequence,
      triggers: state.config.triggers,
    };
    const jsonStr = JSON.stringify(liveExport, null, 2);
    const fname = `${liveExport.name.replace(/[^a-z0-9_-]+/gi, "_")}.json`;
    openModal(
      "Export Profile JSON (Live Config)",
      `<textarea readonly>${escHtml(jsonStr)}</textarea>
       <div class="btn-row mt-10"><button class="btn-secondary-sm" id="btnDlProf">Download .json</button></div>`,
      "Copy JSON",
      () => {
        navigator.clipboard && navigator.clipboard.writeText(jsonStr);
        toast("Profile JSON copied to clipboard");
      }
    );
    const dl = $("btnDlProf");
    if (dl) dl.onclick = () => downloadJsonFile(fname, jsonStr);
  };
  $("btnProfileImport").onclick = () => {
    openModal("Import Profile JSON", `<textarea id="impProfArea" placeholder="Paste profile JSON here…"></textarea>`, "Import", () => {
      const val = $("impProfArea").value.trim();
      if (val) ipc("import_profile_json", { json: val });
    });
  };

  // =========================================================================
  // SETTINGS
  // =========================================================================
  $("accentPicker").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !state.config) return;
    state.config.prefs.accent = b.dataset.val;
    renderAll();
    scheduleSave();
  });
  $("surfacePicker").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !state.config) return;
    state.config.prefs.surface = b.dataset.val;
    renderAll();
    scheduleSave();
  });
  bindCheck("prefAlwaysOnTop", (v) => (state.config.prefs.always_on_top = v));
  bindCheck("prefMinToTray", (v) => (state.config.prefs.minimize_to_tray_on_close = v));
  bindCheck("prefStartMin", (v) => (state.config.prefs.start_minimized = v));
  bindCheck("prefStartup", (v) => (state.config.prefs.launch_at_startup = v));
  bindCheck("prefSound", (v) => (state.config.prefs.sound_cues = v));
  bindCheck("prefSpin", (v) => (state.config.prefs.high_precision_spin = v));
  bindCheck("prefFailsafe", (v) => (state.config.prefs.failsafe_corner = v));
  bindCheck("prefAntiSelf", (v) => (state.config.prefs.anti_self_click = v));
  $("btnOpenDataDir").onclick = () => ipc("open_config_dir");
  $("btnClearLogs").onclick = () => ipc("clear_logs");
  $("btnResetStats").onclick = () => {
    confirmDialog("Reset Lifetime Stats", "Reset all lifetime click counts, session count, runtime, and peak CPS to zero?", "Reset", () => {
      ipc("reset_stats");
      toast("Lifetime stats reset");
    });
  };

  // =========================================================================
  // BUILT-IN CLICK TEST PAD & LIVE WAVEFORM CHART
  // =========================================================================
  const tp = {
    count: 0,
    scrolls: 0,
    times: [],
    intervals: [],
    peakCps: 0,
    chartHistory: new Array(60).fill(0),
  };
  const testPadEl = $("testPad");
  testPadEl.addEventListener("mouseenter", () => ipc("set_allow_self_click_temp", { allow: true }));
  testPadEl.addEventListener("mouseleave", () => ipc("set_allow_self_click_temp", { allow: false }));

  function handleTestClick(e, typeLabel) {
    const now = performance.now();
    tp.count++;
    if (tp.times.length > 0) {
      const dt = now - tp.times[tp.times.length - 1];
      tp.intervals.push(dt);
      if (tp.intervals.length > 100) tp.intervals.shift();
    }
    tp.times.push(now);
    const cutoff = now - 1000;
    while (tp.times.length && tp.times[0] < cutoff) tp.times.shift();
    const cps = tp.times.length;
    if (cps > tp.peakCps) tp.peakCps = cps;

    $("tpCount").textContent = tp.count.toLocaleString();
    $("tpCps").textContent = cps.toFixed(1);
    $("tpPeak").textContent = tp.peakCps.toFixed(1);
    if (tp.intervals.length > 0) {
      const avg = tp.intervals.reduce((a, b) => a + b, 0) / tp.intervals.length;
      const variance = tp.intervals.reduce((a, b) => a + (b - avg) ** 2, 0) / tp.intervals.length;
      $("tpAvgMs").textContent = `${avg.toFixed(1)} ms`;
      $("tpJitter").textContent = `±${Math.sqrt(variance).toFixed(1)} ms`;
    }
    const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift"].filter(Boolean).join("+");
    $("tpLast").textContent = `${mods ? mods + "+" : ""}${typeLabel} @ (${Math.round(e.offsetX)}, ${Math.round(e.offsetY)})`;
    testPadEl.classList.add("flash");
    setTimeout(() => testPadEl.classList.remove("flash"), 80);
  }
  testPadEl.addEventListener("mousedown", (e) => {
    const names = ["Left", "Middle", "Right", "X1", "X2"];
    handleTestClick(e, names[e.button] || `Btn${e.button}`);
  });
  testPadEl.addEventListener("contextmenu", (e) => e.preventDefault());
  testPadEl.addEventListener("wheel", (e) => {
    e.preventDefault();
    tp.scrolls++;
    $("tpScrollCount").textContent = `Scroll events: ${tp.scrolls}`;
    handleTestClick(e, e.deltaY < 0 ? "Scroll Up" : "Scroll Down");
  });
  $("btnTestReset").onclick = () => {
    tp.count = 0; tp.scrolls = 0; tp.times = []; tp.intervals = []; tp.peakCps = 0;
    tp.chartHistory.fill(0);
    $("tpCount").textContent = "0";
    $("tpCps").textContent = "0.0";
    $("tpPeak").textContent = "0.0";
    $("tpAvgMs").textContent = "—";
    $("tpJitter").textContent = "—";
    $("tpScrollCount").textContent = "Scroll events: 0";
    $("tpLast").textContent = "Waiting for input…";
  };

  function resizeChart() {
    const canvas = $("cpsChart");
    const rect = canvas.getBoundingClientRect();
    if (rect.width > 10) {
      canvas.width = Math.round(rect.width * (window.devicePixelRatio || 1));
      canvas.height = Math.round(170 * (window.devicePixelRatio || 1));
    }
  }
  window.addEventListener("resize", resizeChart);

  function drawChart() {
    const canvas = $("cpsChart");
    const ctx = canvas.getContext("2d");
    const w = canvas.width;
    const h = canvas.height;
    if (!w || !h) return;
    const now = performance.now();
    const cutoff = now - 1000;
    while (tp.times.length && tp.times[0] < cutoff) tp.times.shift();
    const cur = tp.times.length;
    tp.chartHistory.push(cur);
    if (tp.chartHistory.length > 60) tp.chartHistory.shift();

    ctx.clearRect(0, 0, w, h);
    const maxV = Math.max(10, ...tp.chartHistory, state.config?.clicker?.target_cps || 0) * 1.15;
    const pad = 20;

    // Grid lines
    ctx.strokeStyle = "rgba(255,255,255,0.06)";
    ctx.lineWidth = 1;
    for (let i = 0; i <= 4; i++) {
      const y = pad + ((h - pad * 2) * i) / 4;
      ctx.beginPath();
      ctx.moveTo(0, y);
      ctx.lineTo(w, y);
      ctx.stroke();
    }

    // Target CPS reference line (when CPS mode is active)
    if (state.config?.clicker?.interval_mode === "cps" && state.config.clicker.target_cps > 0 && state.config.clicker.target_cps <= 1000) {
      const tgt = state.config.clicker.target_cps;
      const ty = h - pad - (tgt / maxV) * (h - pad * 2);
      ctx.save();
      ctx.setLineDash([6, 5]);
      ctx.strokeStyle = "rgba(255,255,255,0.28)";
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.moveTo(0, ty);
      ctx.lineTo(w, ty);
      ctx.stroke();
      ctx.restore();
    }

    const accent = getComputedStyle(document.documentElement).getPropertyValue("--accent").trim() || "#10b981";
    ctx.beginPath();
    tp.chartHistory.forEach((v, i) => {
      const x = (i / (tp.chartHistory.length - 1)) * w;
      const y = h - pad - (v / maxV) * (h - pad * 2);
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    });
    ctx.strokeStyle = accent;
    ctx.lineWidth = 2.4;
    ctx.stroke();

    ctx.lineTo(w, h - pad);
    ctx.lineTo(0, h - pad);
    ctx.closePath();
    ctx.fillStyle = accent + "24";
    ctx.fill();
  }
  setInterval(drawChart, 120);

  // =========================================================================
  // TELEMETRY & BACKEND EVENT HANDLER
  // =========================================================================
  function applyTelemetry(t) {
    state.telemetry = t;
    const pill = $("statusPill");
    pill.className = `status-pill state-${t.state}`;
    const labels = {
      idle: tr("idle"),
      countdown: tr("countdown"),
      waiting_trigger: tr("armed"),
      running: tr("running"),
      paused: tr("paused"),
      recording: tr("recording"),
    };
    $("statusLabel").textContent = labels[t.state] || t.state;
    $("statusDetail").textContent = t.status_detail || "";

    const active = ["running", "paused", "waiting_trigger", "countdown"].includes(t.state);
    $("btnStartStop").classList.toggle("running", active);
    $("startStopLabel").textContent = active ? tr("stop") : tr("start");
    $("btnPause").disabled = !active;

    // Simple Mode telemetry mirror
    const sp = $("simpleStatusPill");
    if (sp) {
      sp.className = `status-pill state-${t.state}`;
      $("simpleStatusLabel").textContent = labels[t.state] || t.state;
      $("simpleCps").textContent = Number(t.live_cps || 0).toFixed(1);
      $("simpleClicks").textContent = Number(t.session_clicks || 0).toLocaleString();
      $("btnSimpleStartStop").classList.toggle("running", active);
      $("simpleStartStopLabel").textContent = active ? tr("stop") : tr("start");
      $("btnSimplePause").disabled = !active;
    }
    // Keep live banner memoized
    if (t.input_blocked_warning !== applyTelemetry._lastBlocked) {
      applyTelemetry._lastBlocked = t.input_blocked_warning;
      updateSmartBanner();
    }

    const isRec = t.state === "recording";
    $("btnMacroRecord").classList.toggle("recording", isRec);
    $("macroRecLabel").textContent = isRec ? `${tr("stop")} (${t.recorded_events_count})` : tr("btn_record");

    $("topCps").textContent = Number(t.live_cps || 0).toFixed(1);
    $("topClicks").textContent = Number(t.session_clicks || 0).toLocaleString();
    $("topTime").textContent = fmtTime(t.elapsed_sec);

    $("liveCursorCoords").textContent = `${t.cursor_x}, ${t.cursor_y}`;
    $("liveCursorHex").textContent = t.cursor_color_hex;
    $("liveCursorSwatch").style.background = t.cursor_color_hex;

    $("idleReadout").textContent = `${Number(t.idle_seconds || 0).toFixed(1)}s`;
    $("fgWindowReadout").textContent = t.active_window_title || "—";
    $("clockNow").textContent = new Date().toLocaleTimeString("en-GB", { hour12: false });

    if (t.pixel_probe) {
      $("pxLiveSwatch").style.background = t.pixel_probe.hex;
      $("pxLiveHex").textContent = `Current: ${t.pixel_probe.hex}`;
      $("pxLiveDist").textContent = `Distance: ${t.pixel_probe.distance}`;
      const badge = $("pxLiveMatch");
      badge.textContent = t.pixel_probe.matched ? "MATCH" : "NO MATCH";
      badge.className = `badge-state ${t.pixel_probe.matched ? "match" : ""}`;
    }

    // Highlight active step/event during playback
    document.querySelectorAll(".step-card").forEach((el, i) => {
      el.classList.toggle("active-step", active && t.mode === "sequence" && i === t.active_step_index);
    });
    document.querySelectorAll(".ev-table tr[data-ev]").forEach((el) => {
      el.classList.toggle("active-ev", active && t.mode === "macro" && parseInt(el.dataset.ev, 10) === t.active_step_index);
    });

    // Lifetime stats & logs
    $("stLifeClicks").textContent = Number(t.lifetime_clicks || 0).toLocaleString();
    $("stLifeSessions").textContent = Number(t.lifetime_sessions || 0).toLocaleString();
    $("stLifeTime").textContent = fmtTime(t.lifetime_runtime_sec);
    $("stPeakCps").textContent = Number(t.all_time_peak_cps || 0).toFixed(1);

    const logBox = $("logBox");
    if (logBox && Array.isArray(t.recent_logs)) {
      const logs = t.recent_logs;
      const last = logs.length ? logs[logs.length - 1] : null;
      const logKey = `${logs.length}:${last ? last.ts : ""}:${last ? last.message : ""}`;
      if (logKey !== applyTelemetry._lastLogKey) {
        applyTelemetry._lastLogKey = logKey;
        logBox.innerHTML = logs
          .slice(-60)
          .reverse()
          .map((l) => `<div class="log-row"><span class="log-ts">${escHtml(l.ts)}</span><span class="log-${escHtml(l.level)}">${escHtml(l.message)}</span></div>`)
          .join("");
      }
    }
  }

  window.__pulseReceive = (kind, data) => {
    switch (kind) {
      case "full_state":
        state.config = data.config;
        state.profiles = data.profiles || [];
        state.macros = data.macros || [];
        state.windows = data.windows || [];
        if (data.detected_language) state.detectedLanguage = data.detected_language;
        renderAll();
        if (data.telemetry) applyTelemetry(data.telemetry);
        break;
      case "config_updated":
        state.config = data;
        renderAll();
        break;
      case "telemetry":
        applyTelemetry(data);
        break;
      case "windows_list":
        state.windows = data || [];
        renderWindowsSelect();
        break;
      case "macros_list":
        state.macros = data || [];
        renderMacroLibrary();
        break;
      case "macro_updated":
        if (state.config) {
          state.config.active_macro = data;
          renderAll();
        }
        break;
      case "profiles_list":
        state.profiles = data.profiles || [];
        if (state.config && data.active_id) state.config.active_profile_id = data.active_id;
        renderProfiles();
        break;
      case "hotkey_captured":
        state.capturingTarget = null;
        if (data.target && data.target.startsWith("seq_key:")) {
          const idx = parseInt(data.target.split(":")[1], 10);
          if (state.config.sequence.steps[idx]) {
            state.config.sequence.steps[idx].key_vk = data.binding.code;
            state.config.sequence.steps[idx].key_name = data.binding.display;
            renderSequenceList();
            scheduleSave();
          }
        } else if (state.config) {
          state.config.hotkeys = data.hotkeys;
          renderAll();
        }
        toast(`Bound ${data.binding.display}`);
        break;
      case "picker_result": {
        const r = data;
        if (!state.config) break;
        if (r.purpose === "fixed_point") {
          state.config.clicker.location_mode = "fixed_point";
          const useRel =
            state.config.triggers.window.enabled &&
            state.config.triggers.window.client_relative &&
            state.config.triggers.window.hwnd !== 0;
          state.config.clicker.fixed_x = useRel ? r.rel_x : r.x;
          state.config.clicker.fixed_y = useRel ? r.rel_y : r.y;
          toast(`Fixed target set to (${r.x}, ${r.y})`);
        } else if (r.purpose === "region") {
          state.config.clicker.location_mode = "random_region";
          state.config.clicker.region = { x: r.x, y: r.y, width: r.width, height: r.height };
          toast(`Region set: ${r.width}×${r.height} at (${r.x}, ${r.y})`);
        } else if (r.purpose === "pixel_trigger") {
          state.config.triggers.pixel.x = r.x;
          state.config.triggers.pixel.y = r.y;
          state.config.triggers.pixel.target_color_hex = r.color_hex;
          if (state.config.triggers.pixel.mode === "disabled") {
            state.config.triggers.pixel.mode = "click_while_match";
          }
          toast(`Pixel set: ${r.color_hex} at (${r.x}, ${r.y})`);
        } else if (r.purpose === "target_window") {
          state.config.triggers.window.enabled = true;
          state.config.triggers.window.hwnd = r.hwnd;
          state.config.triggers.window.title = r.window_title;
          state.config.triggers.window.process_name = r.process_name;
          ipc("list_windows");
          toast(`Targeting: ${r.window_title || r.process_name}`);
        } else if (r.purpose === "seq_add") {
          const n = state.config.sequence.steps.length + 1;
          state.config.sequence.steps.push(newStep({ label: `Click #${n}`, x: r.x, y: r.y }));
          toast(`Added step #${n} at (${r.x}, ${r.y})`);
        } else if (r.purpose.startsWith("seq_step:")) {
          const idx = parseInt(r.purpose.split(":")[1], 10);
          if (state.config.sequence.steps[idx]) {
            state.config.sequence.steps[idx].x = r.x;
            state.config.sequence.steps[idx].y = r.y;
          }
        } else if (r.purpose.startsWith("seq_end:")) {
          const idx = parseInt(r.purpose.split(":")[1], 10);
          if (state.config.sequence.steps[idx]) {
            state.config.sequence.steps[idx].end_x = r.x;
            state.config.sequence.steps[idx].end_y = r.y;
          }
        } else if (r.purpose.startsWith("seq_px:")) {
          const idx = parseInt(r.purpose.split(":")[1], 10);
          if (state.config.sequence.steps[idx]) {
            state.config.sequence.steps[idx].pixel_x = r.x;
            state.config.sequence.steps[idx].pixel_y = r.y;
            state.config.sequence.steps[idx].pixel_color_hex = r.color_hex;
          }
        }
        renderAll();
        scheduleSave();
        break;
      }
      case "pixel_sampled":
        if (state.config && data.hex) {
          state.config.triggers.pixel.target_color_hex = data.hex;
          renderAll();
          scheduleSave();
          toast(`Sampled ${data.hex}`);
        }
        break;
      case "toast":
        toast(data.message, data.level || "ok");
        break;
    }
  };

  ipc("init");
})();
