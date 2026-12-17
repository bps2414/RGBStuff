mod performance;

use performance::AutoEco;
use rgb_automation::{
    AutomationEvent, AutomationWatcher, RunningAppInfo, list_running_windowed_apps,
};
use rgb_capture::{AMBILIGHT_H, AMBILIGHT_W, AudioSpectrumSampler, CpuLoadSampler, ScreenSampler};
use rgb_core::{
    AppConfig, AutomationConfig, CloseAction, DevicePlacement, DeviceSnapshot, EffectKind,
    EffectParams, HardwareEffect, HubImportReport, KeyboardHwEffect, Locale, UiPrefs,
    import_local_hub_presets,
};
use rgb_core::{LightingProfile, config::Performance};
use rgb_drivers::DeviceManager;
use rgb_engine::{EngineStatus, LightingEngine};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, EventTarget, Manager, RunEvent, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent, Wry,
};
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_positioner::{Position, WindowExt};
use tauri_plugin_updater::{Update, UpdaterExt};

const POPOVER_LABEL: &str = "tray-popover";
const STUDIO_LABEL: &str = "studio";
/// Config writes are coalesced so slider/drag spam does not hit the disk on every event.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(400);
/// The UI preview only needs ~30 fps; hardware keeps its own per-bus pacing.
const PREVIEW_INTERVAL: Duration = Duration::from_millis(33);

/// Pushed to every open window whenever state changes outside that window
/// (tray menu, automations, the other window), so the UI never goes stale.
const STATE_EVENT: &str = "rgb://state";
const TRAY_ID: &str = "rgbstuff-tray";
/// The keyboard that can run its own firmware animations.
const KEYBOARD_ID: &str = "aula-f75-he";

#[derive(Debug, Clone, Serialize)]
pub struct BootstrapState {
    pub config: AppConfig,
    pub engine_status: EngineStatus,
    pub eco_reason: Option<&'static str>,
    pub save_error: Option<String>,
    pub editing: bool,
    pub devices: Vec<DeviceSnapshot>,
    pub canvas_width: usize,
    pub canvas_height: usize,
    pub active_rule_app: Option<String>,
    /// Night mode is enabled *and* the clock is inside its window right now.
    pub night_mode_active: bool,
    /// What actually reaches the LEDs: global x profile, capped by night mode.
    pub output_brightness: u8,
    pub app_version: String,
    /// A newer release found by the updater, if any.
    pub available_update: Option<UpdateInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: Option<String>,
}

/// The update found by the last check, ready to download and install.
struct PendingUpdate(Mutex<Option<Update>>);

const UPDATE_CHECK_DELAY: Duration = Duration::from_secs(15);
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, Serialize)]
pub struct HubImportResponse {
    pub state: BootstrapState,
    pub report: HubImportReport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum BatteryAlertLevel {
    Normal,
    Warn,
    Critical,
}

struct CoreRuntime {
    config_path: PathBuf,
    config: AppConfig,
    engine: LightingEngine,
    devices: DeviceManager,
    screen_sampler: ScreenSampler,
    audio_sampler: AudioSpectrumSampler,
    cpu_sampler: CpuLoadSampler,
    /// Firmware animation last handed to the keyboard (`None` = it follows the canvas).
    keyboard_hw_sent: Option<HardwareEffect>,
    preview_channel: Option<Channel<InvokeResponseBody>>,
    last_preview: Instant,
    config_dirty_since: Option<Instant>,
    effective: AppConfig,
    locked: bool,
    idle: bool,
    foreground: String,
    auto: AutoEco,
    save_error: Option<String>,
    read_only: bool,
    originals: HashMap<String, LightingProfile>,
    preview_full: bool,
    preview_visible: bool,
    studio_minimized: bool,
    active_rule_app: Option<String>,
    night_mode_active: bool,
    battery_alert_levels: HashMap<String, BatteryAlertLevel>,
    available_update: Option<UpdateInfo>,
}

impl CoreRuntime {
    fn snapshot(&self) -> BootstrapState {
        BootstrapState {
            config: AppConfig {
                active_profile_id: self.effective.active_profile_id.clone(),
                power_on: self.effective.power_on,
                ..self.config.clone()
            },
            engine_status: LightingEngine::status_for(&self.effective),
            eco_reason: self.auto.reason(&self.config.ui),
            save_error: self.save_error.clone(),
            editing: self
                .originals
                .contains_key(&self.effective.active_profile_id),
            devices: self.devices.snapshots(),
            canvas_width: self.engine.canvas.width,
            canvas_height: self.engine.canvas.height,
            active_rule_app: self.active_rule_app.clone(),
            night_mode_active: self.night_dimming(),
            output_brightness: LightingEngine::effective_brightness(&self.effective),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            available_update: self.available_update.clone(),
        }
    }

    fn night_dimming(&self) -> bool {
        self.night_mode_active && self.config.automation.night_mode_enabled
    }

    fn save_config(&mut self) {
        if self.read_only {
            self.config_dirty_since = None;
            return;
        }
        let mut saved = self.config.clone();
        for p in &mut saved.profiles {
            if let Some(original) = self.originals.get(&p.id) {
                *p = original.clone();
            }
        }
        match saved.save_atomic(&self.config_path) {
            Ok(()) => {
                self.save_error = None;
                self.config_dirty_since = None;
            }
            Err(err) => {
                self.save_error = Some(err.to_string());
                self.config_dirty_since = Some(Instant::now());
            }
        }
    }

    fn save_delay(&self) -> Duration {
        if self.save_error.is_some() {
            Duration::from_secs(5)
        } else {
            SAVE_DEBOUNCE
        }
    }

    fn mark_config_dirty(&mut self) {
        self.config_dirty_since = Some(Instant::now());
    }

    // Rebuild only on state transitions. Never persist lock, idle, game or rule overrides.
    fn recompute(&mut self) {
        let mut eff = self.config.clone();
        if let Some(exe) = &self.active_rule_app
            && let Some(rule) = eff
                .automation
                .app_rules
                .iter()
                .find(|r| r.enabled && normalize_exe_match(&r.executable, exe))
        {
            if rule.profile_id == "off" {
                eff.power_on = false;
            } else if eff.profiles.iter().any(|p| p.id == rule.profile_id) {
                eff.active_profile_id.clone_from(&rule.profile_id);
            }
        }
        if (self.locked && eff.automation.auto_off_on_lock)
            || (self.idle && eff.automation.idle_timeout_mins > 0)
        {
            eff.power_on = false;
        }
        self.engine.brightness_limit = if self.night_dimming() {
            eff.automation.night_brightness
        } else {
            100
        };
        eff.global_brightness = eff.global_brightness.min(self.engine.brightness_limit);
        if self.auto.reason(&eff.ui).is_some() {
            eff.ui.performance = Performance::Eco;
        }
        let (_, capture, ram) = eff.ui.performance.rates();
        self.screen_sampler.set_fps(capture);
        self.engine
            .pacer
            .configure_hz("asgard-ddr4-smbus", ram.into());
        self.effective = eff;
    }

    fn resolve_rule(&mut self) {
        let keep = self.auto.keep_ambilight(&self.config.ui)
            && self
                .config
                .active_profile()
                .is_some_and(|p| p.effect.kind == EffectKind::Ambilight);
        self.active_rule_app = self
            .config
            .automation
            .app_rules
            .iter()
            .find(|r| r.enabled && normalize_exe_match(&r.executable, &self.foreground))
            .filter(|rule| !keep || rule.profile_id == "off")
            .map(|_| self.foreground.clone());
    }

    fn begin_edit(&mut self, id: &str) -> Option<&mut LightingProfile> {
        if self.effective.active_profile_id != id {
            return None;
        }
        let p = self.config.profiles.iter_mut().find(|p| p.id == id)?;
        if !self.originals.contains_key(id) {
            self.originals.insert(id.to_owned(), p.clone());
        }
        Some(p)
    }

    fn preview_active(&self) -> bool {
        !self.studio_minimized && self.preview_visible && self.preview_channel.is_some()
    }

    fn has_canvas_consumer(&self) -> bool {
        if self.preview_active() {
            return true;
        }
        let firmware = self
            .effective
            .active_profile()
            .is_some_and(|p| p.keyboard_fx.is_some());
        self.effective.placements.iter().any(|p| {
            p.brightness > 0
                && !(firmware && p.device_id == KEYBOARD_ID)
                && self.devices.available(&p.device_id)
        })
    }

    fn should_tick(&self) -> bool {
        self.engine.pending_apply()
            || (self.engine.should_tick(&self.effective) && self.has_canvas_consumer())
    }

    fn sync_capture_providers(&mut self) {
        let active_effect = self
            .effective
            .active_profile()
            .map(|p| p.effect.kind)
            .unwrap_or(EffectKind::Solid);
        let visible =
            LightingEngine::effective_brightness(&self.effective) > 0 && self.has_canvas_consumer();
        let want_ambilight = visible && active_effect.needs_screen_capture();
        let want_audio = visible && active_effect.needs_audio_capture();

        if want_ambilight {
            if !self.screen_sampler.is_running() {
                self.screen_sampler.start();
            }
        } else if self.screen_sampler.is_running() {
            self.screen_sampler.stop();
        }

        if want_audio {
            if !self.audio_sampler.is_running() {
                self.audio_sampler.start();
            }
        } else if self.audio_sampler.is_running() {
            self.audio_sampler.stop();
        }
    }

    fn apply_tick(&mut self, force_hardware: bool) {
        self.sync_capture_providers();
        let eff_cfg = &self.effective;

        let screen_buf = if self.screen_sampler.is_running() {
            self.screen_sampler.latest_frame()
        } else {
            None
        };
        let screen_arg = screen_buf
            .as_deref()
            .map(|buf| (AMBILIGHT_W, AMBILIGHT_H, buf));

        let audio_bands = if self.audio_sampler.is_running() {
            self.audio_sampler.latest_bands()
        } else {
            Vec::new()
        };

        let wants_cpu = eff_cfg.power_on
            && eff_cfg
                .active_profile()
                .is_some_and(|p| p.effect.kind.needs_cpu_load());
        self.engine.cpu_load = if wants_cpu {
            self.cpu_sampler.load()
        } else {
            0.0
        };

        self.engine.render_step(eff_cfg, screen_arg, &audio_bands);

        // Keyboard on a firmware animation: hand it over once, skip canvas frames.
        let keyboard_fx = keyboard_hw_target(eff_cfg, self.engine.brightness_limit);
        if keyboard_fx.is_none() && self.keyboard_hw_sent.take().is_some() {
            // Back to the canvas: the next frame must reach the keyboard even if
            // it matches the last one sent before the animation took over.
            self.engine.dirty.invalidate(KEYBOARD_ID);
            self.engine.pacer.clear(KEYBOARD_ID);
        }
        if let Some(fx) = keyboard_fx
            && (force_hardware || self.keyboard_hw_sent != Some(fx))
        {
            self.devices.apply_device_hardware_effect(KEYBOARD_ID, fx);
            self.keyboard_hw_sent = Some(fx);
        }

        let now = Instant::now();
        let mut deferred = false;
        for placement in &eff_cfg.placements {
            if keyboard_fx.is_some() && placement.device_id == KEYBOARD_ID {
                continue;
            }
            // A bus that is still inside its pacing window must not be skipped for good
            // on static effects: keep the engine ticking until every device got the frame.
            if !force_hardware && !self.engine.pacer.should_send(&placement.device_id, now) {
                deferred = true;
                continue;
            }
            let local_pts = self.devices.local_points_for(&placement.device_id);
            if let Some(colors) =
                self.engine
                    .sample_for_device(eff_cfg, placement, local_pts, now, force_hardware)
            {
                self.devices
                    .apply_device_frame(&placement.device_id, &colors);
            }
        }
        if deferred {
            self.engine.defer_static_apply();
        }

        let interval = if self.preview_full {
            PREVIEW_INTERVAL
        } else {
            Duration::from_millis(220)
        };
        if self.preview_active()
            && (force_hardware
                || self.last_preview.elapsed() >= interval
                || !self.engine.should_tick(eff_cfg))
        {
            self.publish_preview();
        }
    }

    fn publish_preview(&mut self) {
        if !self.preview_active() {
            return;
        }
        let Some(ch) = &self.preview_channel else {
            return;
        };
        self.last_preview = Instant::now();
        let pixels = &self.engine.canvas.pixels;
        let frame = if self.preview_full {
            pixels.clone()
        } else {
            // Only the accent color is needed outside the Canvas tab.
            let mut rgb = [0u32; 3];
            let mut weight = 0;
            for px in pixels.chunks_exact(3).step_by(31) {
                let w = 1 + u32::from(px.iter().max().unwrap() - px.iter().min().unwrap());
                for i in 0..3 {
                    rgb[i] += u32::from(px[i]) * w;
                }
                weight += w;
            }
            rgb.map(|v| (v / weight.max(1)) as u8).to_vec()
        };
        if ch.send(InvokeResponseBody::Raw(frame)).is_err() {
            self.preview_channel = None;
        }
    }
}

/// The firmware animation the keyboard should run right now, with its final
/// brightness, or `None` when it follows the canvas (or the lights are off).
fn keyboard_hw_target(cfg: &AppConfig, limit: u8) -> Option<HardwareEffect> {
    let profile = cfg.active_profile()?;
    let fx = profile.keyboard_fx?;
    if !cfg.power_on || profile.effect.kind == EffectKind::Off {
        return None;
    }
    let device_gain = cfg
        .placements
        .iter()
        .find(|p| p.device_id == KEYBOARD_ID)
        .map_or(100, |p| p.brightness as u32);
    let pct = LightingEngine::effective_brightness(cfg) as u32 * device_gain / 100;
    Some(HardwareEffect {
        mode: fx.mode,
        color: fx.color,
        colorful: fx.colorful,
        speed: fx.speed,
        reverse: fx.reverse,
        brightness_pct: pct.min(limit.into()) as u8,
    })
}

struct SharedState {
    runtime: Arc<Mutex<CoreRuntime>>,
    watcher: AutomationWatcher,
    wake: Sender<()>,
}

impl SharedState {
    /// Mutates config and lets the engine thread do the hardware I/O. Never touches
    /// devices or disk here, so callers (UI commands, tray menu) return immediately.
    /// Every other open window gets the new state; `caller` already has it.
    fn mutate_and_wake<F>(
        &self,
        app: &AppHandle,
        caller: Option<&str>,
        f: F,
    ) -> Result<BootstrapState, String>
    where
        F: FnOnce(&mut CoreRuntime),
    {
        let snap = {
            let mut rt = self.runtime.lock().map_err(|_| "runtime lock poisoned")?;
            f(&mut rt);
            rt.recompute();
            rt.engine.mark_needs_apply();
            rt.mark_config_dirty();
            rt.snapshot()
        };
        let _ = self.wake.send(());
        broadcast_state(app, &snap, caller);
        Ok(snap)
    }

    /// Config-only change (no lighting re-apply), saved right away.
    fn mutate_and_save<F>(
        &self,
        app: &AppHandle,
        caller: Option<&str>,
        f: F,
    ) -> Result<BootstrapState, String>
    where
        F: FnOnce(&mut CoreRuntime),
    {
        let snap = {
            let mut rt = self.runtime.lock().map_err(|_| "runtime lock poisoned")?;
            f(&mut rt);
            rt.recompute();
            rt.save_config();
            if rt.config_dirty_since.is_some() {
                let _ = self.wake.send(());
            }
            rt.snapshot()
        };
        broadcast_state(app, &snap, caller);
        Ok(snap)
    }
}

/// Listeners register per window (`getCurrentWebviewWindow().listen`), so the
/// filter can skip the window that already got the state as a command result.
fn broadcast_state(app: &AppHandle, snap: &BootstrapState, except: Option<&str>) {
    let _ = app.emit_filter(STATE_EVENT, snap, |target| match target {
        EventTarget::WebviewWindow { label }
        | EventTarget::Webview { label }
        | EventTarget::Window { label }
        | EventTarget::AnyLabel { label } => Some(label.as_str()) != except,
        EventTarget::Any | EventTarget::App => except.is_none(),
        _ => false,
    });
}

fn broadcast_from_runtime(app: &AppHandle) {
    let state = app.state::<SharedState>();
    let snap = match state.runtime.lock() {
        Ok(rt) => rt.snapshot(),
        Err(_) => return,
    };
    broadcast_state(app, &snap, None);
}

fn quit_app(app: &AppHandle) {
    if let Ok(mut rt) = app.state::<SharedState>().runtime.lock()
        && rt.config_dirty_since.is_some()
    {
        rt.save_config();
    }
    app.exit(0);
}

/// Studio close button / Alt+F4: tray (destroying the webview to free WebView2
/// memory) or quit, as chosen in Settings.
fn handle_studio_close(app: &AppHandle) {
    let state = app.state::<SharedState>();
    let (action, show_hint, locale) = match state.runtime.lock() {
        Ok(mut rt) => {
            let action = rt.config.ui.close_action;
            let hint = action == CloseAction::Tray && !rt.config.ui.tray_hint_shown;
            if hint {
                rt.config.ui.tray_hint_shown = true;
                rt.save_config();
            }
            (action, hint, rt.config.locale)
        }
        Err(_) => (CloseAction::Tray, false, Locale::PtBr),
    };

    match action {
        CloseAction::Quit => quit_app(app),
        CloseAction::Tray => {
            if let Some(win) = app.get_webview_window(STUDIO_LABEL) {
                let _ = win.destroy();
            }
            if show_hint {
                let body = match locale {
                    Locale::PtBr => {
                        "O RGBStuff continua rodando na bandeja. Clique no ícone para abrir; dá pra mudar isso em Configurações."
                    }
                    Locale::EnUs => {
                        "RGBStuff keeps running in the tray. Click the icon to open it; you can change this in Settings."
                    }
                };
                let _ = app
                    .notification()
                    .builder()
                    .title("RGBStuff")
                    .body(body)
                    .show();
            }
        }
    }
}

fn apply_win11_mica(window: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    {
        let _ = window_vibrancy::apply_mica(window, Some(true));
    }
    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

fn toggle_popover(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(POPOVER_LABEL) {
        let _ = win.destroy();
        return;
    }

    let builder = WebviewWindowBuilder::new(
        app,
        POPOVER_LABEL,
        WebviewUrl::App("index.html?window=popover".into()),
    )
    .title("RGBStuff")
    .inner_size(380.0, 520.0)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false);

    if let Ok(win) = builder.build() {
        apply_win11_mica(&win);
        let _ = win.move_window(Position::TrayCenter);
        let _ = win.show();
        let _ = win.set_focus();

        let win_clone = win.clone();
        win.on_window_event(move |event| {
            if let WindowEvent::Focused(false) = event {
                let _ = win_clone.destroy();
            }
        });
    }
}

fn open_or_focus_studio(app: &AppHandle) -> Result<(), String> {
    if let Some(popover) = app.get_webview_window(POPOVER_LABEL) {
        let _ = popover.destroy();
    }

    if let Some(win) = app.get_webview_window(STUDIO_LABEL) {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return Ok(());
    }

    let win = WebviewWindowBuilder::new(
        app,
        STUDIO_LABEL,
        WebviewUrl::App("index.html?window=studio".into()),
    )
    .title("RGBStuff Studio")
    .inner_size(1240.0, 780.0)
    .min_inner_size(980.0, 640.0)
    .decorations(false)
    .transparent(true)
    .center()
    .visible(false)
    .build()
    .map_err(|e| e.to_string())?;

    apply_win11_mica(&win);
    let _ = win.show();
    let _ = win.set_focus();

    let handle = app.clone();
    win.on_window_event(move |event| {
        // Also gate the stream natively. WebView visibility events may arrive late
        // when minimizing with the taskbar or Win+D.
        let minimized = match event {
            WindowEvent::Resized(size) => Some(size.width == 0 || size.height == 0),
            WindowEvent::Focused(true) => Some(false),
            _ => None,
        };
        if let Some(minimized) = minimized
            && let Ok(mut rt) = handle.state::<SharedState>().runtime.lock()
            && minimized != rt.studio_minimized
        {
            rt.studio_minimized = minimized;
            rt.publish_preview();
            let _ = handle.state::<SharedState>().wake.send(());
        }
        if let WindowEvent::Destroyed = event
            && let Ok(mut rt) = handle.state::<SharedState>().runtime.lock()
        {
            rt.preview_channel = None;
            rt.studio_minimized = false;
            rt.preview_visible = false;
        }
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            handle_studio_close(&handle);
        }
    });

    Ok(())
}

#[tauri::command(async)]
fn get_bootstrap_state(state: State<'_, SharedState>) -> Result<BootstrapState, String> {
    let mut rt = state.runtime.lock().map_err(|_| "runtime lock poisoned")?;
    rt.devices.poll_telemetry();
    Ok(rt.snapshot())
}

#[tauri::command(async)]
fn set_power(
    on: bool,
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    state.mutate_and_wake(window.app_handle(), Some(window.label()), |rt| {
        rt.config.power_on = on;
    })
}

#[tauri::command(async)]
fn set_brightness(
    brightness: u8,
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    state.mutate_and_wake(window.app_handle(), Some(window.label()), |rt| {
        rt.config.global_brightness = brightness.min(100);
    })
}

#[tauri::command(async)]
fn select_profile(
    profile_id: String,
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    state.mutate_and_wake(window.app_handle(), Some(window.label()), |rt| {
        apply_profile_selection(rt, &profile_id);
    })
}

fn apply_profile_selection(rt: &mut CoreRuntime, profile_id: &str) {
    if rt.config.profiles.iter().any(|p| p.id == profile_id) {
        rt.config.active_profile_id = profile_id.to_string();
        rt.config.power_on = true;
        rt.active_rule_app = None;
    }
}

#[tauri::command(async)]
fn update_effect(
    profile_id: String,
    effect: EffectParams,
    profile_brightness: Option<u8>,
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    state.mutate_and_wake(window.app_handle(), Some(window.label()), |rt| {
        if effect.kind == EffectKind::Off {
            return;
        }
        if let Some(profile) = rt.begin_edit(&profile_id) {
            profile.effect = effect;
            if let Some(b) = profile_brightness {
                profile.brightness = b.min(100);
            }
            rt.config.power_on = true;
        }
    })
}

/// Sets (or clears, with `None`) the keyboard firmware animation of the active profile.
#[tauri::command(async)]
fn update_keyboard_fx(
    profile_id: String,
    fx: Option<KeyboardHwEffect>,
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    state.mutate_and_wake(window.app_handle(), Some(window.label()), |rt| {
        if let Some(profile) = rt.begin_edit(&profile_id) {
            profile.keyboard_fx = fx.map(|mut f| {
                f.mode = f.mode.clamp(2, 19);
                f.speed = f.speed.clamp(1, 5);
                f
            });
        }
    })
}

#[tauri::command(async)]
fn profile_action(
    action: String,
    profile_id: String,
    value: String,
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    let app = window.app_handle();
    let snap = state.mutate_and_wake(app, Some(window.label()), |rt| {
        if profile_id != rt.effective.active_profile_id {
            return;
        }
        let Some(idx) = rt.config.profiles.iter().position(|p| p.id == profile_id) else {
            return;
        };
        let name: String = value
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(42)
            .collect();
        match action.as_str() {
            "save" => {
                rt.originals.remove(&profile_id);
            }
            "undo" => {
                if let Some(original) = rt.originals.remove(&profile_id) {
                    rt.config.profiles[idx] = original;
                }
            }
            "rename" if !name.is_empty() => {
                if let Some(original) = rt.originals.get_mut(&profile_id) {
                    original.name.clone_from(&name);
                }
                rt.config.profiles[idx].name = name;
            }
            "new" | "copy" | "preset" if !name.is_empty() => {
                let mut item = rt.config.profiles[idx].clone();
                if action == "new" {
                    item.effect = EffectParams {
                        kind: EffectKind::Solid,
                        ..EffectParams::default()
                    };
                    item.brightness = 100;
                    item.keyboard_fx = None;
                }
                let timestamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                item.id = format!("{action}-{timestamp}");
                item.name = name;
                if action == "preset" {
                    rt.config.presets.push(item);
                } else {
                    // Save As commits the draft under a new ID. Switching back must
                    // show the original saved profile.
                    if action == "copy"
                        && let Some(original) = rt.originals.remove(&profile_id)
                    {
                        rt.config.profiles[idx] = original;
                    }
                    let id = item.id.clone();
                    rt.config.profiles.push(item);
                    apply_profile_selection(rt, &id);
                }
            }
            "delete"
                if rt.config.profiles.len() > 1
                    && !rt
                        .config
                        .automation
                        .app_rules
                        .iter()
                        .any(|rule| rule.profile_id == profile_id) =>
            {
                rt.config.profiles.remove(idx);
                rt.originals.remove(&profile_id);
                let id = rt.config.profiles[0].id.clone();
                apply_profile_selection(rt, &id);
            }
            "favorite" => {
                if rt.config.favorites.contains(&value) {
                    rt.config.favorites.retain(|id| id != &value);
                } else {
                    rt.config.favorites.push(value);
                }
            }
            "remove_preset" => {
                rt.config.presets.retain(|p| p.id != value);
                rt.config.favorites.retain(|id| id != &value);
            }
            "apply" => {
                if let Some(preset) = rt.config.presets.iter().find(|p| p.id == value).cloned()
                    && let Some(p) = rt.begin_edit(&profile_id)
                {
                    p.effect = preset.effect;
                    p.brightness = preset.brightness;
                    p.keyboard_fx = preset.keyboard_fx;
                    rt.config.power_on = true;
                }
            }
            _ => {}
        }
    })?;
    if matches!(action.as_str(), "new" | "copy" | "rename" | "delete") {
        refresh_tray_menu(app);
    }
    Ok(snap)
}

#[tauri::command(async)]
fn update_placement(
    mut placement: DevicePlacement,
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    placement.brightness = placement.brightness.min(200);
    state.mutate_and_wake(window.app_handle(), Some(window.label()), |rt| {
        if let Some(existing) = rt
            .config
            .placements
            .iter_mut()
            .find(|p| p.device_id == placement.device_id)
        {
            *existing = placement;
        } else {
            rt.config.placements.push(placement);
        }
    })
}

#[tauri::command(async)]
fn update_aura_led_counts(
    counts: [usize; 2],
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    state.mutate_and_wake(window.app_handle(), Some(window.label()), |rt| {
        let c0 = counts[0].clamp(1, 120);
        let c1 = counts[1].clamp(1, 120);
        rt.config.aura_argb_led_counts = [c0, c1];
        rt.devices.update_aura_led_counts([c0, c1]);
        if let Some(pl) = rt
            .config
            .placements
            .iter_mut()
            .find(|p| p.device_id == "asus-aura-0b05-19af")
        {
            pl.led_count = c0 + c1;
        }
    })
}

#[tauri::command(async)]
fn set_locale(
    locale: Locale,
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    let snap = state.mutate_and_save(window.app_handle(), Some(window.label()), |rt| {
        rt.config.locale = locale;
    })?;
    // Tray menu labels follow the UI language.
    refresh_tray_menu(window.app_handle());
    Ok(snap)
}

#[tauri::command(async)]
fn update_ui_prefs(
    prefs: UiPrefs,
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    let snap = state.mutate_and_wake(window.app_handle(), Some(window.label()), |rt| {
        let old = &rt.config.ui;
        let refresh_rule = old.auto_games != prefs.auto_games
            || old.keep_ambilight != prefs.keep_ambilight
            || old.extra_games != prefs.extra_games;
        rt.auto.foreground(&rt.foreground, &prefs);
        rt.config.ui = prefs;
        if refresh_rule {
            rt.resolve_rule();
        }
    })?;
    refresh_tray_menu(window.app_handle());
    Ok(snap)
}

#[tauri::command(async)]
fn update_automation(
    automation: AutomationConfig,
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    let app = window.app_handle();
    let mut automation = automation;
    let autostart_before = state
        .runtime
        .lock()
        .map(|rt| rt.config.automation.start_with_windows)
        .unwrap_or(!automation.start_with_windows);
    if automation.start_with_windows != autostart_before {
        automation.start_with_windows = sync_autostart(app, automation.start_with_windows);
    }

    state.watcher.update_config(automation.clone());
    // Night mode / brightness caps may change what reaches the LEDs.
    state.mutate_and_wake(app, Some(window.label()), |rt| {
        rt.config.automation = automation;
        rt.resolve_rule();
    })
}

/// Makes the Windows "Run" entry match `want`. Returns what actually stuck, so
/// the toggle never shows "on" when the registry write failed.
fn sync_autostart(app: &AppHandle, want: bool) -> bool {
    let autolaunch = app.autolaunch();
    // Re-enabling also refreshes the path after the installer moved the exe.
    let _ = if want {
        autolaunch.enable()
    } else {
        autolaunch.disable()
    };
    autolaunch.is_enabled().unwrap_or(want)
}

#[tauri::command(async)]
fn list_running_apps() -> Vec<RunningAppInfo> {
    list_running_windowed_apps()
}

#[tauri::command(async)]
fn import_hub_presets(
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<HubImportResponse, String> {
    let report = import_local_hub_presets();
    let items = report.items.clone();
    let snap = state.mutate_and_save(window.app_handle(), Some(window.label()), |rt| {
        rt.config.imported_hub_presets = items;
    })?;
    Ok(HubImportResponse {
        state: snap,
        report,
    })
}

#[tauri::command(async)]
fn refresh_devices(
    window: WebviewWindow,
    state: State<'_, SharedState>,
) -> Result<BootstrapState, String> {
    state.mutate_and_wake(window.app_handle(), Some(window.label()), |rt| {
        rt.devices.reconnect_all();
        rt.keyboard_hw_sent = None;
    })
}

#[tauri::command(async)]
fn subscribe_canvas_preview(
    channel: Channel<InvokeResponseBody>,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let mut guard = state.runtime.lock().map_err(|_| "runtime lock poisoned")?;
    guard.preview_channel = Some(channel);
    guard.publish_preview();
    Ok(())
}

#[tauri::command]
fn preview_mode(full: bool, visible: bool, state: State<'_, SharedState>) -> Result<(), String> {
    let mut guard = state.runtime.lock().map_err(|_| "runtime lock poisoned")?;
    guard.preview_full = full;
    guard.preview_visible = visible;
    guard.publish_preview();
    let _ = state.wake.send(());
    Ok(())
}

#[tauri::command]
fn open_studio(app: AppHandle) -> Result<(), String> {
    open_or_focus_studio(&app)
}

#[tauri::command]
fn window_minimize(win: WebviewWindow) -> Result<(), String> {
    win.minimize().map_err(|e| e.to_string())?;
    if let Ok(mut rt) = win.state::<SharedState>().runtime.lock() {
        rt.studio_minimized = true;
    }
    Ok(())
}

#[tauri::command]
fn window_toggle_maximize(win: WebviewWindow) -> Result<(), String> {
    if win.is_maximized().unwrap_or(false) {
        win.unmaximize().map_err(|e| e.to_string())
    } else {
        win.maximize().map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn window_close(win: WebviewWindow) -> Result<(), String> {
    if win.label() == STUDIO_LABEL {
        handle_studio_close(win.app_handle());
        Ok(())
    } else {
        win.destroy().map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn quit_app_command(app: AppHandle) {
    quit_app(&app);
}

fn profile_label(locale: Locale, id: &str, fallback: &str) -> String {
    let pt = matches!(locale, Locale::PtBr);
    if !id.eq_ignore_ascii_case(fallback) {
        return fallback.to_owned();
    }
    match id {
        "work" => {
            if pt {
                "Trabalho"
            } else {
                "Work"
            }
        }
        "gaming" => "Gaming",
        "ambilight" => "Ambilight",
        "audio" => {
            if pt {
                "Áudio"
            } else {
                "Audio"
            }
        }
        "night" => {
            if pt {
                "Noturno"
            } else {
                "Night"
            }
        }
        "off" => {
            if pt {
                "Apagar"
            } else {
                "Off"
            }
        }
        _ => fallback,
    }
    .to_string()
}

fn build_tray_menu(
    app: &AppHandle,
    config: &AppConfig,
    devices: &[DeviceSnapshot],
    update: Option<&UpdateInfo>,
) -> tauri::Result<Menu<Wry>> {
    let pt = matches!(config.locale, Locale::PtBr);

    // Battery lines for the devices picked in Settings, in that order.
    let battery_items = config
        .ui
        .tray_battery_devices
        .iter()
        .filter_map(|id| devices.iter().find(|d| &d.id == id))
        .map(|dev| {
            let tel = dev.telemetry.as_ref().filter(|t| t.connected);
            let value = match tel.and_then(|t| t.percent.map(|p| (p, t.charging))) {
                Some((p, true)) => format!("{p}% \u{26A1}"),
                Some((p, false)) => format!("{p}%"),
                None if tel.is_some() => "\u{2014}".to_string(),
                None => (if pt { "desconectado" } else { "disconnected" }).to_string(),
            };
            MenuItem::with_id(
                app,
                format!("battery:{}", dev.id),
                format!("\u{1F50B} {}: {}", dev.name, value),
                true,
                None::<&str>,
            )
        })
        .collect::<tauri::Result<Vec<_>>>()?;
    let update_item = update
        .map(|u| {
            MenuItem::with_id(
                app,
                "install_update",
                if pt {
                    format!("Instalar atualiza\u{e7}\u{e3}o {}", u.version)
                } else {
                    format!("Install update {}", u.version)
                },
                true,
                None::<&str>,
            )
        })
        .transpose()?;
    let open_item = MenuItem::with_id(
        app,
        "open_studio",
        if pt {
            "Abrir RGBStuff Studio"
        } else {
            "Open RGBStuff Studio"
        },
        true,
        None::<&str>,
    )?;
    let toggle_item = MenuItem::with_id(
        app,
        "toggle_power",
        if pt {
            "Ligar / desligar RGB"
        } else {
            "Toggle RGB"
        },
        true,
        None::<&str>,
    )?;

    let profile_items = config
        .profiles
        .iter()
        .map(|p| {
            MenuItem::with_id(
                app,
                format!("profile:{}", p.id),
                profile_label(config.locale, &p.id, &p.name),
                true,
                None::<&str>,
            )
        })
        .collect::<tauri::Result<Vec<_>>>()?;
    let profile_refs: Vec<&dyn IsMenuItem<Wry>> = profile_items
        .iter()
        .map(|i| i as &dyn IsMenuItem<Wry>)
        .collect();
    let profiles = Submenu::with_items(
        app,
        if pt { "Perfis" } else { "Profiles" },
        true,
        &profile_refs,
    )?;

    let brightness_items = [25u8, 50, 75, 100]
        .iter()
        .map(|b| {
            MenuItem::with_id(
                app,
                format!("brightness:{b}"),
                format!("{b}%"),
                true,
                None::<&str>,
            )
        })
        .collect::<tauri::Result<Vec<_>>>()?;
    let brightness_refs: Vec<&dyn IsMenuItem<Wry>> = brightness_items
        .iter()
        .map(|i| i as &dyn IsMenuItem<Wry>)
        .collect();
    let brightness = Submenu::with_items(
        app,
        if pt { "Brilho" } else { "Brightness" },
        true,
        &brightness_refs,
    )?;

    let quit_item = MenuItem::with_id(
        app,
        "quit",
        if pt { "Sair" } else { "Quit" },
        true,
        None::<&str>,
    )?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    let mut items: Vec<&dyn IsMenuItem<Wry>> = Vec::new();
    for b in &battery_items {
        items.push(b);
    }
    if !battery_items.is_empty() {
        items.push(&sep3);
    }
    items.push(&open_item);
    if let Some(u) = &update_item {
        items.push(u);
    }
    items.extend([
        &sep1 as &dyn IsMenuItem<Wry>,
        &toggle_item,
        &profiles,
        &brightness,
        &sep2,
        &quit_item,
    ]);
    Menu::with_items(app, &items)
}

/// Rebuilds the tray right-click menu. Must run without the runtime lock held:
/// menu calls hop to the main thread, which may itself be waiting on that lock.
fn refresh_tray_menu(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let (config, devices, update) = {
        let state = app.state::<SharedState>();
        let Ok(rt) = state.runtime.lock() else {
            return;
        };
        (
            rt.config.clone(),
            rt.devices.snapshots(),
            rt.available_update.clone(),
        )
    };
    if let Ok(menu) = build_tray_menu(app, &config, &devices, update.as_ref()) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn handle_tray_menu(app: &AppHandle, id: &str) {
    let state = app.state::<SharedState>();
    match id {
        "open_studio" => {
            let _ = open_or_focus_studio(app);
        }
        "toggle_power" => {
            let _ = state.mutate_and_wake(app, None, |rt| {
                rt.config.power_on = !rt.config.power_on;
            });
        }
        "quit" => quit_app(app),
        "install_update" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = install_update_inner(&app).await;
            });
        }
        other => {
            if let Some(pid) = other.strip_prefix("profile:") {
                let pid = pid.to_string();
                let _ = state.mutate_and_wake(app, None, |rt| apply_profile_selection(rt, &pid));
            } else if let Some(b) = other
                .strip_prefix("brightness:")
                .and_then(|b| b.parse::<u8>().ok())
            {
                let _ = state.mutate_and_wake(app, None, |rt| {
                    rt.config.global_brightness = b.min(100);
                });
            }
        }
    }
}

fn normalize_exe_match(rule_exe: &str, active_exe: &str) -> bool {
    let r = rule_exe.trim().to_ascii_lowercase();
    let a = active_exe.trim().to_ascii_lowercase();
    if r.is_empty() || a.is_empty() {
        return false;
    }
    r == a || format!("{r}.exe") == a
}

/// Battery alerts; returns the tray tooltip text.
fn battery_notifications(app: &AppHandle, rt: &mut CoreRuntime) -> String {
    let snapshots = rt.devices.snapshots();
    let mut tooltip_parts = vec!["RGBStuff".to_string()];

    for dev in snapshots {
        if let Some(tel) = dev.telemetry {
            if let Some(pct) = tel.percent {
                tooltip_parts.push(format!("{}: {}%", dev.name, pct));
                let warn = rt.config.automation.low_battery_warn_pct;
                let crit = rt.config.automation.low_battery_crit_pct;
                let new_level = if tel.charging || pct > warn {
                    BatteryAlertLevel::Normal
                } else if pct <= crit {
                    BatteryAlertLevel::Critical
                } else {
                    BatteryAlertLevel::Warn
                };

                let prev_level = rt
                    .battery_alert_levels
                    .get(&dev.id)
                    .copied()
                    .unwrap_or(BatteryAlertLevel::Normal);

                if new_level > prev_level {
                    let body = match rt.config.locale {
                        Locale::PtBr => format!("{} está com {}% de bateria.", dev.name, pct),
                        Locale::EnUs => format!("{} battery is at {}%.", dev.name, pct),
                    };
                    let _ = app
                        .notification()
                        .builder()
                        .title("RGBStuff")
                        .body(body)
                        .show();
                }
                rt.battery_alert_levels.insert(dev.id, new_level);
            }
        }
    }

    tooltip_parts.join(" · ")
}

/// Asks GitHub Releases for a newer version and remembers it for the UI and tray.
async fn check_update_inner(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
    let update = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?;
    let info = update.as_ref().map(|u| UpdateInfo {
        version: u.version.clone(),
        notes: u.body.clone().filter(|b| !b.trim().is_empty()),
    });
    if let Ok(mut pending) = app.state::<PendingUpdate>().0.lock() {
        *pending = update;
    }

    let state = app.state::<SharedState>();
    let (snap, newly_found, locale) = {
        let mut rt = state.runtime.lock().map_err(|_| "runtime lock poisoned")?;
        let newly_found = info.is_some() && rt.available_update != info;
        rt.available_update = info.clone();
        (rt.snapshot(), newly_found, rt.config.locale)
    };
    broadcast_state(app, &snap, None);
    refresh_tray_menu(app);
    if newly_found && let Some(u) = &info {
        let body = match locale {
            Locale::PtBr => format!(
                "RGBStuff {} est\u{e1} dispon\u{ed}vel. Instale pelo menu da bandeja ou em Configura\u{e7}\u{f5}es.",
                u.version
            ),
            Locale::EnUs => format!(
                "RGBStuff {} is available. Install it from the tray menu or in Settings.",
                u.version
            ),
        };
        let _ = app
            .notification()
            .builder()
            .title("RGBStuff")
            .body(body)
            .show();
    }
    Ok(info)
}

/// Downloads, verifies (minisign) and runs the installer; the app exits during install.
async fn install_update_inner(app: &AppHandle) -> Result<(), String> {
    let pending = app
        .state::<PendingUpdate>()
        .0
        .lock()
        .ok()
        .and_then(|mut p| p.take());
    let update = match pending {
        Some(u) => u,
        None => app
            .updater()
            .map_err(|e| e.to_string())?
            .check()
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no update available")?,
    };
    if let Ok(mut rt) = app.state::<SharedState>().runtime.lock()
        && rt.config_dirty_since.is_some()
    {
        rt.save_config();
    }
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    app.restart();
}

#[tauri::command]
async fn check_for_update(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    check_update_inner(&app).await
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    install_update_inner(&app).await
}

fn spawn_update_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(UPDATE_CHECK_DELAY).await;
        loop {
            let enabled = app
                .state::<SharedState>()
                .runtime
                .lock()
                .map(|rt| rt.config.ui.auto_update_check)
                .unwrap_or(false);
            if enabled {
                let _ = check_update_inner(&app).await;
            }
            tokio::time::sleep(UPDATE_CHECK_INTERVAL).await;
        }
    });
}

fn spawn_engine_loop(
    app: AppHandle,
    tray: TrayIcon,
    runtime: Arc<Mutex<CoreRuntime>>,
    wake_rx: Receiver<()>,
) {
    // Dedicated OS thread: HID/SMBus writes block, so they must not run on the
    // tokio workers that also serve IPC commands.
    let spawned = std::thread::Builder::new()
        .name("rgb-engine".into())
        .spawn(move || {
            let mut last_telemetry = Instant::now();
            // Battery polls run in the background; read their result a bit later.
            let mut telemetry_due: Option<Instant> = Some(Instant::now());
            loop {
                let tick_start = Instant::now();
                let mut tooltip = None;
                let (wait, dynamic) = {
                    let mut rt = match runtime.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    if last_telemetry.elapsed() >= Duration::from_secs(60) {
                        rt.devices.poll_telemetry();
                        last_telemetry = Instant::now();
                        telemetry_due = Some(last_telemetry + Duration::from_secs(3));
                    }
                    if telemetry_due.is_some_and(|t| Instant::now() >= t) {
                        telemetry_due = None;
                        tooltip = Some(battery_notifications(&app, &mut rt));
                        broadcast_state(&app, &rt.snapshot(), None);
                    }
                    if rt.auto.due() {
                        let before = rt.auto.reason(&rt.config.ui);
                        let load = if rt.config.ui.auto_cpu {
                            rt.cpu_sampler.load()
                        } else {
                            0.0
                        };
                        rt.auto.poll(load);
                        if before != rt.auto.reason(&rt.config.ui) {
                            rt.recompute();
                            rt.engine.mark_needs_apply();
                            broadcast_state(&app, &rt.snapshot(), None);
                        }
                    }
                    if rt.should_tick() {
                        rt.apply_tick(false);
                    } else if rt.screen_sampler.is_running() || rt.audio_sampler.is_running() {
                        rt.sync_capture_providers();
                    }
                    if rt
                        .config_dirty_since
                        .is_some_and(|t| t.elapsed() >= rt.save_delay())
                    {
                        let had_error = rt.save_error.is_some();
                        rt.save_config();
                        if had_error != rt.save_error.is_some() {
                            broadcast_state(&app, &rt.snapshot(), None);
                        }
                    }

                    let dynamic = rt.should_tick();
                    let mut wait = if dynamic {
                        // Fixed cadence: the tick's own work counts against the frame.
                        Duration::from_secs_f64(1.0 / rt.effective.ui.performance.rates().0 as f64)
                            .saturating_sub(tick_start.elapsed())
                    } else {
                        if rt.engine.should_tick(&rt.effective)
                            || rt.config.ui.auto_cpu
                            || rt.auto.reason(&rt.config.ui).is_some()
                        {
                            Duration::from_secs(1)
                        } else {
                            Duration::from_secs(60)
                        }
                    };
                    if let Some(t) = rt.config_dirty_since {
                        wait = wait.min(rt.save_delay().saturating_sub(t.elapsed()));
                    }
                    if let Some(t) = telemetry_due {
                        wait = wait.min(t.saturating_duration_since(Instant::now()));
                    }
                    (wait, dynamic)
                };

                if let Some(text) = tooltip {
                    let _ = tray.set_tooltip(Some(text));
                    refresh_tray_menu(&app);
                }

                if dynamic {
                    // recv_timeout rounds up to the ~15.6 ms system timer (→ ~32 fps);
                    // thread::sleep uses a high-resolution timer. A pending wake is
                    // picked up on the next tick, at most one frame later.
                    std::thread::sleep(wait);
                    loop {
                        match wake_rx.try_recv() {
                            Ok(()) => continue,
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => return,
                        }
                    }
                } else {
                    match wake_rx.recv_timeout(wait) {
                        Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    while wake_rx.try_recv().is_ok() {}
                }
            }
        });
    if let Err(e) = spawned {
        eprintln!("failed to spawn engine thread: {e}");
    }
}

fn spawn_automation_loop(
    app: AppHandle,
    runtime: Arc<Mutex<CoreRuntime>>,
    wake: Sender<()>,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<AutomationEvent>,
) {
    tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let mut changed = false;
            if let Ok(mut rt) = runtime.lock() {
                match ev {
                    AutomationEvent::SessionLocked => rt.locked = true,
                    AutomationEvent::SessionUnlocked => rt.locked = false,
                    AutomationEvent::SystemResumed => {
                        rt.devices.reconnect_all();
                        rt.keyboard_hw_sent = None;
                    }
                    AutomationEvent::IdleChanged(idle) => rt.idle = idle,
                    AutomationEvent::ForegroundAppChanged(exe) => {
                        let before = (rt.active_rule_app.clone(), rt.auto.reason(&rt.config.ui));
                        rt.foreground = exe;
                        let CoreRuntime {
                            auto,
                            foreground,
                            config,
                            ..
                        } = &mut *rt;
                        auto.foreground(foreground, &config.ui);
                        rt.resolve_rule();
                        if before == (rt.active_rule_app.clone(), rt.auto.reason(&rt.config.ui)) {
                            continue;
                        }
                    }
                    AutomationEvent::NightModeChanged(active) => rt.night_mode_active = active,
                }
                rt.recompute();
                rt.engine.mark_needs_apply();
                changed = true;
            }
            if changed {
                let _ = wake.send(());
                broadcast_from_runtime(&app);
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let config_path =
        AppConfig::default_config_path().unwrap_or_else(|_| PathBuf::from("rgbstuff.toml"));
    let (config, save_error) = match AppConfig::load_or_default(&config_path) {
        Ok(config) => (config, None),
        Err(err) => {
            // Leave the original file and the backup untouched. Never migrate the
            // backup in place, even if the previous run stopped mid-upgrade.
            let recovered = AppConfig::recover_backup(&config_path);
            let message = match &recovered {
                Some(_) => format!("config.toml.pre-v3 · {err}"),
                None => err.to_string(),
            };
            (recovered.unwrap_or_default(), Some(message))
        }
    };
    let initial_automation = config.automation.clone();
    let devices = DeviceManager::new(config.aura_argb_led_counts);
    let mut engine = LightingEngine::new();
    engine.render_step(&config, None, &[]);

    let runtime = Arc::new(Mutex::new(CoreRuntime {
        config_path,
        effective: config.clone(),
        config,
        locked: false,
        idle: false,
        auto: AutoEco::default(),
        foreground: String::new(),
        read_only: save_error.is_some(),
        save_error,
        originals: HashMap::new(),
        preview_full: false,
        preview_visible: false,
        studio_minimized: false,
        engine,
        devices,
        screen_sampler: ScreenSampler::new(),
        audio_sampler: AudioSpectrumSampler::new(),
        cpu_sampler: CpuLoadSampler::new(),
        keyboard_hw_sent: None,
        preview_channel: None,
        last_preview: Instant::now(),
        config_dirty_since: None,
        active_rule_app: None,
        night_mode_active: false,
        battery_alert_levels: HashMap::new(),
        available_update: None,
    }));
    let (wake_tx, wake_rx) = std::sync::mpsc::channel::<()>();
    let (watcher, auto_rx) = AutomationWatcher::start(initial_automation);

    if let Ok(mut rt) = runtime.lock() {
        rt.recompute();
        rt.apply_tick(true);
    }

    let loop_runtime = Arc::clone(&runtime);
    let auto_runtime = Arc::clone(&runtime);
    let auto_wake = wake_tx.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let _ = open_or_focus_studio(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(PendingUpdate(Mutex::new(None)))
        .manage(SharedState {
            runtime,
            watcher,
            wake: wake_tx,
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            let config_now = {
                let state = handle.state::<SharedState>();
                let mut rt = state.runtime.lock().map_err(|_| "runtime lock poisoned")?;
                // The config is the source of truth for "start with Windows".
                let want = rt.config.automation.start_with_windows;
                let actual = if rt.read_only {
                    want
                } else {
                    sync_autostart(&handle, want)
                };
                if actual != want {
                    rt.config.automation.start_with_windows = actual;
                    rt.save_config();
                }
                rt.config.clone()
            };
            let devices_now = handle
                .state::<SharedState>()
                .runtime
                .lock()
                .map(|rt| rt.devices.snapshots())
                .unwrap_or_default();
            let menu = build_tray_menu(&handle, &config_now, &devices_now, None)?;

            let tray = TrayIconBuilder::with_id(TRAY_ID)
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("RGBStuff")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| handle_tray_menu(app, event.id.as_ref()))
                .on_tray_icon_event(|tray, event| {
                    let app = tray.app_handle();
                    tauri_plugin_positioner::on_tray_event(app, &event);
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_popover(app);
                    }
                })
                .build(app)?;

            spawn_engine_loop(app.handle().clone(), tray, loop_runtime, wake_rx);
            spawn_automation_loop(app.handle().clone(), auto_runtime, auto_wake, auto_rx);
            spawn_update_loop(app.handle().clone());

            let start_minimized = std::env::args().any(|a| a == "--minimized");
            if !start_minimized {
                let _ = open_or_focus_studio(app.handle());
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_state,
            set_power,
            set_brightness,
            select_profile,
            update_effect,
            update_keyboard_fx,
            profile_action,
            update_placement,
            update_aura_led_counts,
            set_locale,
            update_ui_prefs,
            update_automation,
            list_running_apps,
            import_hub_presets,
            refresh_devices,
            subscribe_canvas_preview,
            preview_mode,
            open_studio,
            window_minimize,
            window_toggle_maximize,
            window_close,
            quit_app_command,
            check_for_update,
            install_update,
        ])
        .build(tauri::generate_context!())
        .expect("error while building RGBStuff")
        .run(|_app, event| {
            // Closing the last window must not end the process: RGBStuff lives
            // in the tray. Only an explicit exit (tray "Quit", app.exit) has a code.
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
            }
        });
}
