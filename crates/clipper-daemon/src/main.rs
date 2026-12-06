#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use clipper_daemon::{native, recorder};

use clipper_core::{
    config::{settings_path, Language, Settings},
    ffmpeg::{self, Device},
    geometry::{clamp_region_to_monitor, physical_region, Monitor, SelectionRect},
    ipc::{CopyMode, DaemonState, Endpoint, IpcRequest, IpcResponse, Status},
    keylog::{
        format_summary_text, generate_annotations_ass, load_keylog,
        normalize_annotations_for_region, reconcile_log_geometry, save_keylog,
        summarize_annotations, Annotation, CoordinateSystem, KeystrokeLog,
    },
    now_ms,
    ring::{companion_events_path, ring_path, save_clip_to_path, Clip, Ring},
};
use recorder::{Job, CANCEL, STOP};
use serde::Serialize;
use std::{
    fs, io,
    path::PathBuf,
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_notification::NotificationExt;

const KEEP_WARM: Duration = Duration::from_secs(300);

#[derive(Clone)]
struct Selection {
    monitor: Monitor,
    monitor_index: usize,
    previous: usize,
    generation: u64,
    save_target: Option<PathBuf>,
}

struct Recording {
    signal: Arc<AtomicU8>,
    borders: Vec<usize>,
    hud_positioned: bool,
    hud_ready: bool,
}

#[derive(Clone, Serialize)]
struct ToastContext {
    clip_id: String,
    duration_ms: u64,
    size_bytes: u64,
    has_keystrokes: bool,
    keystroke_count: usize,
    has_mouse_events: bool,
    mouse_event_count: usize,
    copied_with_events: bool,
    auto_copied: bool,
    language: Language,
}

#[derive(Clone, Serialize)]
struct AnnotatorContext {
    clip_id: String,
    width: u32,
    height: u32,
    region_height: u32,
    banner_height_px: u32,
    duration_ms: u64,
    fps: u8,
    language: Language,
    existing_count: usize,
    annotations: Vec<Annotation>,
}

struct Session {
    settings: Settings,
    selection: Option<Selection>,
    recording: Option<Recording>,
    toast: Option<ToastContext>,
    generation: u64,
    idle_since: Instant,
    error: Option<String>,
    save_dialog_open: bool,
}

impl Session {
    fn state(&self) -> DaemonState {
        if self.recording.is_some() {
            DaemonState::Recording
        } else if self.selection.is_some() {
            DaemonState::Selecting
        } else {
            DaemonState::Idle
        }
    }
}

struct Shared {
    session: Mutex<Session>,
    ring: Ring,
    settings_file: PathBuf,
}

#[derive(Clone, Serialize)]
struct OverlayContext {
    settings: Settings,
    monitor: Monitor,
    generation: u64,
}

fn context(session: &Session) -> Option<OverlayContext> {
    let selection = session.selection.as_ref()?;
    let mut settings = session.settings.clone();
    settings.save_target_path = selection.save_target.clone();
    Some(OverlayContext {
        settings,
        monitor: selection.monitor.clone(),
        generation: selection.generation,
    })
}

fn msg(lang: Language, en: &'static str, zh: &'static str) -> &'static str {
    if lang == Language::Zh {
        zh
    } else {
        en
    }
}

fn current_language(app: &AppHandle) -> Language {
    app.state::<Shared>()
        .session
        .lock()
        .unwrap()
        .settings
        .language
}

fn build_tray_menu(
    app: &AppHandle,
    lang: Language,
    hotkey: &str,
) -> tauri::Result<Menu<tauri::Wry>> {
    let wake_label = if lang == Language::Zh {
        format!("唤醒框选录制（{hotkey}）")
    } else {
        format!("Wake Capture Overlay ({hotkey})")
    };
    let wake = MenuItem::with_id(app, "wake", wake_label, true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "stop", msg(lang, "Stop Recording", "停止录制"), true, None::<&str>)?;
    let cancel = MenuItem::with_id(app, "cancel", msg(lang, "Cancel Recording", "取消录制"), true, None::<&str>)?;
    let clear = MenuItem::with_id(app, "purge", msg(lang, "Purge Expired Cache", "清理过期缓存"), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", msg(lang, "Quit", "退出"), true, None::<&str>)?;
    Menu::with_items(app, &[&wake, &stop, &cancel, &clear, &quit])
}

fn tray_tooltip(lang: Language, recording: bool) -> &'static str {
    if recording {
        msg(lang, "Cue · Recording", "Cue · 录制中")
    } else {
        "Cue"
    }
}

fn refresh_tray(app: &AppHandle, lang: Language, hotkey: &str, recording: bool) {
    let handle = app.clone();
    let hotkey = hotkey.to_string();
    let _ = app.run_on_main_thread(move || {
        if let Some(tray) = handle.tray_by_id("clipper") {
            if let Ok(menu) = build_tray_menu(&handle, lang, &hotkey) {
                let _ = tray.set_menu(Some(menu));
            }
            let _ = tray.set_tooltip(Some(tray_tooltip(lang, recording)));
        }
    });
}

fn report(app: &AppHandle, message: String) {
    eprintln!("{message}");
    app.state::<Shared>().session.lock().unwrap().error = Some(message.clone());
    let _ = app.emit_to("overlay", "recording-error", &message);
    let _ = app
        .notification()
        .builder()
        .title("Cue")
        .body(message)
        .show();
}

fn active_monitor(app: &AppHandle, lang: Language) -> Result<(Monitor, usize), String> {
    let cursor = app.cursor_position().map_err(text)?;
    let monitors = app.available_monitors().map_err(text)?;
    let monitor = monitors
        .iter()
        .enumerate()
        .find(|(_, monitor)| {
            let position = monitor.position();
            let size = monitor.size();
            cursor.x >= f64::from(position.x)
                && cursor.x < f64::from(position.x) + f64::from(size.width)
                && cursor.y >= f64::from(position.y)
                && cursor.y < f64::from(position.y) + f64::from(size.height)
        })
        .or_else(|| monitors.iter().enumerate().next())
        .ok_or_else(|| msg(lang, "No available display found.", "没有找到可用显示器。").to_string())?;
    let (index, monitor) = monitor;
    let (position, size) = (monitor.position(), monitor.size());
    Ok((
        Monitor {
            id: format!(
                "{}:{}:{}",
                monitor.name().map_or("", String::as_str),
                position.x,
                position.y
            ),
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
            scale_factor: monitor.scale_factor(),
        },
        index,
    ))
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn floating<'a>(
    app: &'a AppHandle,
    label: &str,
    focused: bool,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App("overlay.html".into()))
        .title("Cue")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .focusable(focused)
        .accept_first_mouse(true)
}

fn overlay(app: &AppHandle) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if matches!(
        ffmpeg::detect_display_session(),
        ffmpeg::DisplaySession::Wayland
    ) {
        let lang = current_language(app);
        return Err(msg(
            lang,
            "Current session is Wayland. Screen capture requires X11.",
            "当前会话是 Wayland。此版本需要 X11 才能录屏。",
        )
        .into());
    }
    let shared = app.state::<Shared>();
    let context = {
        let mut session = shared.session.lock().unwrap();
        let lang = session.settings.language;
        match session.state() {
            DaemonState::Recording => {
                return Err(msg(
                    lang,
                    "Recording in progress. Please stop it first.",
                    "正在录制。请先停止当前录制。",
                )
                .into());
            }
            DaemonState::Selecting => {
                if let Some(window) = app.get_webview_window("overlay") {
                    let _ = window.set_focus();
                }
                return Ok(());
            }
            DaemonState::Idle => {}
        }
        let (monitor, monitor_index) = active_monitor(app, lang)?;
        let previous = native::previous_foreground();
        session.generation = session.generation.wrapping_add(1);
        session.selection = Some(Selection {
            monitor,
            monitor_index,
            previous,
            generation: session.generation,
            save_target: session.settings.save_target_path.clone(),
        });
        session.error = None;
        context(&session).expect("selecting")
    };
    let monitor = &context.monitor;
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = handle.get_webview_window("toast") {
            let _ = window.destroy();
        }
    });
    let existing = app.get_webview_window("overlay");
    let warm = existing.is_some();
    let window = match existing {
        Some(window) => window,
        None => floating(app, "overlay", true).build().map_err(text)?,
    };
    window
        .set_size(PhysicalSize::new(monitor.width, monitor.height))
        .map_err(text)?;
    window
        .set_position(PhysicalPosition::new(monitor.x, monitor.y))
        .map_err(text)?;
    if warm {
        window.emit("selection-context", context).map_err(text)?;
    }
    Ok(())
}

fn queue_wake(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        if let Err(error) = overlay(&app) {
            cancel_selection_native(&app);
            report(&app, error);
        }
    });
}

fn allow(window: &WebviewWindow, label: &str) -> Result<(), String> {
    if window.label() == label {
        Ok(())
    } else {
        let lang = current_language(window.app_handle());
        Err(msg(
            lang,
            "This action is only allowed from the designated native window.",
            "此操作仅能在指定的原生窗口执行。",
        )
        .into())
    }
}

#[tauri::command]
fn overlay_context(
    window: WebviewWindow,
    shared: State<'_, Shared>,
) -> Result<OverlayContext, String> {
    allow(&window, "overlay")?;
    let session = shared.session.lock().unwrap();
    let lang = session.settings.language;
    context(&session).ok_or_else(|| msg(lang, "Selection has not started.", "框选尚未开始。").into())
}

#[tauri::command]
fn overlay_ready(
    window: WebviewWindow,
    shared: State<'_, Shared>,
    generation: u64,
) -> Result<(), String> {
    allow(&window, "overlay")?;
    if let Some(selection) = shared
        .session
        .lock()
        .unwrap()
        .selection
        .as_ref()
        .filter(|selection| selection.generation == generation)
    {
        let monitor = &selection.monitor;
        window
            .set_size(PhysicalSize::new(monitor.width, monitor.height))
            .map_err(text)?;
        window
            .set_position(PhysicalPosition::new(monitor.x, monitor.y))
            .map_err(text)?;
        window.show().map_err(text)?;
        window.set_focus().map_err(text)?;
    }
    Ok(())
}

fn cancel_selection_native(app: &AppHandle) {
    let shared = app.state::<Shared>();
    let mut session = shared.session.lock().unwrap();
    if let Some(selection) = session.selection.take() {
        session.idle_since = Instant::now();
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(window) = handle.get_webview_window("overlay") {
                let _ = window.hide();
            }
            native::restore_foreground(selection.previous);
        });
    }
}

#[tauri::command]
fn set_language(
    window: WebviewWindow,
    shared: State<'_, Shared>,
    language: Language,
) -> Result<(), String> {
    allow(&window, "overlay")?;
    let (hotkey, recording) = {
        let mut session = shared.session.lock().unwrap();
        session.settings.language = language;
        session.settings.save(&shared.settings_file).map_err(text)?;
        (session.settings.hotkey.clone(), session.recording.is_some())
    };
    refresh_tray(window.app_handle(), language, &hotkey, recording);
    Ok(())
}

#[tauri::command]
fn cancel_selection(window: WebviewWindow) -> Result<(), String> {
    allow(&window, "overlay")?;
    cancel_selection_native(window.app_handle());
    Ok(())
}

#[tauri::command]
async fn microphones(window: WebviewWindow) -> Result<Vec<Device>, String> {
    allow(&window, "overlay")?;
    tauri::async_runtime::spawn_blocking(|| {
        native::devices(&ffmpeg::resolve().map_err(text)?).map_err(text)
    })
    .await
    .map_err(text)?
}

#[tauri::command]
async fn pick_save_target(window: WebviewWindow) -> Result<Option<PathBuf>, String> {
    allow(&window, "overlay")?;
    let app = window.app_handle().clone();
    let (lang, generation) = {
        let shared = app.state::<Shared>();
        let session = shared.session.lock().unwrap();
        let lang = session.settings.language;
        let gen_id = session
            .selection
            .as_ref()
            .map(|selection| selection.generation)
            .ok_or_else(|| msg(lang, "Selection has not started.", "框选尚未开始。").to_string())?;
        (lang, gen_id)
    };
    let (sender, receiver) = mpsc::sync_channel(1);
    app.dialog()
        .file()
        .set_parent(&window)
        .set_title(msg(lang, "Choose Output Folder", "选择另存文件夹"))
        .pick_folder(move |folder| {
            let _ = sender.send(folder);
        });
    let path = tauri::async_runtime::spawn_blocking(move || receiver.recv())
        .await
        .map_err(text)?
        .map_err(text)?;
    let Some(path) = path else {
        return Ok(None);
    };
    let path = path.into_path().map_err(text)?;
    let shared = app.state::<Shared>();
    let mut session = shared.session.lock().unwrap();
    if let Some(selection) = session
        .selection
        .as_mut()
        .filter(|selection| selection.generation == generation)
    {
        selection.save_target = Some(path.clone());
        return Ok(Some(path));
    }
    Ok(None)
}

#[tauri::command]
async fn start_recording(
    window: WebviewWindow,
    rect: SelectionRect,
    settings: Settings,
    generation: u64,
) -> Result<(), String> {
    allow(&window, "overlay")?;
    if !window.is_focused().map_err(text)? {
        let lang = current_language(window.app_handle());
        return Err(msg(lang, "Please focus the selection window first.", "请先激活框选窗口。").into());
    }
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || start(&app, rect, settings, generation))
        .await
        .map_err(text)?
}

fn start(
    app: &AppHandle,
    rect: SelectionRect,
    input: Settings,
    generation: u64,
) -> Result<(), String> {
    let shared = app.state::<Shared>();
    let (selection, mut settings) = {
        let session = shared.session.lock().unwrap();
        let lang = input.language;
        let selection = session
            .selection
            .clone()
            .filter(|selection| selection.generation == generation)
            .ok_or_else(|| msg(lang, "Selection has ended.", "框选已结束。").to_string())?;
        (selection, session.settings.clone())
    };
    settings.preset = input.preset;
    settings.custom = input.custom;
    settings.mic_enabled = input.mic_enabled;
    settings.mic_device = input.mic_device;
    settings.keylog_enabled = input.keylog_enabled;
    settings.mouselog_enabled = input.mouselog_enabled;
    settings.language = input.language;
    settings.save_enabled = input.save_enabled;
    settings.save_target_path = selection.save_target.clone();
    let lang = settings.language;
    if settings.save_enabled && settings.save_target_path.is_none() {
        return Err(msg(
            lang,
            "Please choose an output folder or turn off Save Copy.",
            "请选择另存文件夹，或关闭另存为。",
        )
        .into());
    }
    settings.validate().map_err(text)?;
    settings.last_region = Some(clamp_region_to_monitor(&rect, &selection.monitor).map_err(text)?);
    let physical = physical_region(&rect, &selection.monitor).map_err(text)?;
    if settings.preset == clipper_core::config::Preset::Custom {
        settings.custom.width = physical.width;
        settings.custom.height = physical.height;
    }
    let exe = ffmpeg::resolve().map_err(|error| {
        if lang == Language::Zh {
            format!("找不到 FFmpeg：{error}")
        } else {
            format!("FFmpeg not found: {error}")
        }
    })?;
    let capture =
        native::capture(&selection.monitor, &exe, selection.monitor_index).map_err(text)?;
    let microphone = if settings.mic_enabled {
        let available = native::devices(&exe).map_err(text)?;
        let device = settings
            .mic_device
            .as_ref()
            .and_then(|id| available.iter().find(|device| &device.id == id));
        Some(
            device
                .ok_or_else(|| {
                    msg(
                        lang,
                        "Selected microphone is unavailable. Please pick another or mute mic.",
                        "所选麦克风不可用，请重新选择或关闭麦克风。",
                    )
                    .to_string()
                })?
                .id
                .clone(),
        )
    } else {
        None
    };
    let signal = Arc::new(AtomicU8::new(0));
    {
        let mut session = shared.session.lock().unwrap();
        if session
            .selection
            .as_ref()
            .is_none_or(|current| current.generation != generation)
        {
            return Err(msg(lang, "Selection has ended.", "框选已结束。").into());
        }
        if !shared
            .ring
            .make_room(now_ms(), native::clipboard_sequence())
            .map_err(text)?
        {
            return Err(msg(
                lang,
                "Ring cache reached its 12-clip limit while existing clips are still leased. Wait for leases to expire before recording.",
                "缓存已达 12 条，仍在使用的录屏受到保护。请等到租约过期后再录制。",
            )
            .into());
        }
        settings.save(&shared.settings_file).map_err(text)?;
        session.settings = settings.clone();
        session.selection = None;
        session.recording = Some(Recording {
            signal: Arc::clone(&signal),
            borders: Vec::new(),
            hud_positioned: false,
            hud_ready: false,
        });
        session.error = None;
    }
    let job = Job {
        exe,
        capture,
        monitor: selection.monitor.clone(),
        rect: physical,
        settings,
        microphone,
        ring: shared.ring.clone(),
        signal,
    };
    let strip_bounds = native::strips(physical, &selection.monitor);
    let previous = selection.previous;
    let handle = app.clone();
    let (sender, receiver) = mpsc::sync_channel(1);
    let hotkey = job.settings.hotkey.clone();
    let transition = app
        .run_on_main_thread(move || {
            let hidden = handle
                .get_webview_window("overlay")
                .ok_or_else(|| msg(lang, "Selection window was closed.", "框选窗口已关闭。").to_string())
                .and_then(|window| window.hide().map_err(text));
            if let Err(error) = hidden {
                let _ = sender.send(Err(error));
                return;
            }
            native::restore_foreground(previous);
            native::flush_selection_hide();
            let borders = native::show_borders(&handle, &strip_bounds);
            if let Some(recording) = handle
                .state::<Shared>()
                .session
                .lock()
                .unwrap()
                .recording
                .as_mut()
            {
                recording.borders = borders;
            }
            if let Some(tray) = handle.tray_by_id("clipper") {
                if let Ok(menu) = build_tray_menu(&handle, lang, &hotkey) {
                    let _ = tray.set_menu(Some(menu));
                }
                let _ = tray.set_tooltip(Some(tray_tooltip(lang, true)));
            }
            let _ = sender.send(Ok(()));
        })
        .map_err(text)
        .and_then(|()| receiver.recv().map_err(text)?);
    if let Err(error) = transition {
        let mut session = shared.session.lock().unwrap();
        session.recording = None;
        session.idle_since = Instant::now();
        if app.get_webview_window("overlay").is_some() {
            session.selection = Some(selection);
        }
        return Err(error);
    }
    let mic_on = job.microphone.is_some();
    let keylog_on = job.settings.keylog_enabled;
    let mouselog_on = job.settings.mouselog_enabled;
    let language = job.settings.language;
    let live_laser = cfg!(windows);
    if let Some(bounds) = native::hud_bounds(
        physical,
        &selection.monitor,
        mic_on,
        keylog_on || mouselog_on,
        live_laser,
    ) {
        let app = app.clone();
        let signal = Arc::clone(&job.signal);
        let scale = selection.monitor.scale_factor;
        thread::spawn(move || {
            if let Err(error) = create_hud(
                &app,
                bounds,
                scale,
                &signal,
                mic_on,
                keylog_on,
                mouselog_on,
                live_laser,
                language,
            ) {
                eprintln!("recording HUD unavailable: {error}");
            }
        });
    }
    let handle = app.clone();
    thread::spawn(move || record(handle, job));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn create_hud(
    app: &AppHandle,
    bounds: native::Bounds,
    scale_factor: f64,
    signal: &Arc<AtomicU8>,
    mic: bool,
    keylog: bool,
    mouse: bool,
    laser: bool,
    language: Language,
) -> Result<(), String> {
    let mut params = Vec::new();
    if mic {
        params.push("mic=1");
    }
    if keylog {
        params.push("keylog=1");
    }
    if mouse {
        params.push("mouse=1");
    }
    if laser {
        params.push("laser=1");
    }
    params.push(if language == Language::Zh {
        "lang=zh"
    } else {
        "lang=en"
    });
    let url = if params.is_empty() {
        "overlay.html".to_string()
    } else {
        format!("overlay.html?{}", params.join("&"))
    };
    let logical_w = f64::from(bounds.width) / scale_factor;
    let window = WebviewWindowBuilder::new(app, "hud", WebviewUrl::App(url.into()))
        .title("Cue")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .focusable(false)
        .accept_first_mouse(true)
        .content_protected(true)
        .inner_size(logical_w, 32.0)
        .build()
        .map_err(text)?;
    window
        .set_size(PhysicalSize::new(bounds.width, bounds.height))
        .map_err(text)?;
    window
        .set_position(PhysicalPosition::new(bounds.x, bounds.y))
        .map_err(text)?;
    let shared = app.state::<Shared>();
    let mut session = shared.session.lock().unwrap();
    if let Some(recording) = session
        .recording
        .as_mut()
        .filter(|recording| Arc::ptr_eq(&recording.signal, signal))
    {
        recording.hud_positioned = true;
        if recording.hud_ready {
            let window = window.clone();
            app.run_on_main_thread(move || {
                let _ = native::show_hud(&window);
            })
            .map_err(text)?;
        }
    } else {
        let _ = window.destroy();
    }
    Ok(())
}

#[tauri::command]
fn hud_ready(window: WebviewWindow, shared: State<'_, Shared>) -> Result<(), String> {
    allow(&window, "hud")?;
    if let Some(recording) = shared.session.lock().unwrap().recording.as_mut() {
        recording.hud_ready = true;
        if recording.hud_positioned {
            native::show_hud(&window).map_err(text)?;
        }
    }
    Ok(())
}

fn signal(app: &AppHandle, action: u8) -> bool {
    let shared = app.state::<Shared>();
    let session = shared.session.lock().unwrap();
    if let Some(recording) = &session.recording {
        recording.signal.fetch_max(action, Ordering::AcqRel);
        true
    } else {
        false
    }
}

#[tauri::command]
fn hud_action(window: WebviewWindow, action: &str) -> Result<(), String> {
    allow(&window, "hud")?;
    let lang = current_language(window.app_handle());
    let action = match action {
        "stop" => STOP,
        "cancel" => CANCEL,
        _ => return Err(msg(lang, "Unknown recording action.", "未知录制操作。").into()),
    };
    if !signal(window.app_handle(), action) {
        return Err(msg(lang, "No active recording.", "当前没有正在进行的录制。").into());
    }
    Ok(())
}

fn record(app: AppHandle, job: Job) {
    let handle = app.clone();
    let audio_handle = app.clone();
    let keys_handle = app.clone();
    let laser_handle = app.clone();
    let result = job.run(
        move |progress| {
            let _ = handle.emit_to("hud", "recording-progress", progress);
        },
        move |level| {
            let _ = audio_handle.emit_to("hud", "recording-audio-level", level);
        },
        move |keys| {
            let _ = keys_handle.emit_to("hud", "recording-keys", keys);
        },
        move |active| {
            let _ = laser_handle.emit_to("hud", "recording-laser", active);
        },
    );
    let shared = app.state::<Shared>();
    let (borders, published, error) = {
        let mut session = shared.session.lock().unwrap();
        let (published, error) = match result {
            Ok(Some(clip)) if job.signal.load(Ordering::Acquire) == CANCEL => {
                discard_parts(&shared.ring, &clip);
                (None, None)
            }
            Ok(Some(clip)) => match publish(&job, &shared.ring, clip) {
                Ok(clip) => (Some(clip), None),
                Err(error) => (None, Some(error)),
            },
            Ok(None) => (None, None),
            Err(error) => (None, Some(error.to_string())),
        };
        let borders = session
            .recording
            .as_mut()
            .map_or_else(Vec::new, |recording| std::mem::take(&mut recording.borders));
        (borders, published, error)
    };
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        native::hide_borders(&handle, borders);
        if let Some(window) = handle.get_webview_window("hud") {
            let _ = window.destroy();
        }
        if let Some(tray) = handle.tray_by_id("clipper") {
            let _ = tray.set_tooltip(Some("Cue"));
        }
        let shared = handle.state::<Shared>();
        let mut session = shared.session.lock().unwrap();
        session.recording = None;
        session.idle_since = Instant::now();
    });
    if let Some(clip) = published {
        if clip.saved_path.is_none() {
            let toast_app = app.clone();
            let monitor = job.monitor.clone();
            let auto_copied = job.settings.auto_copy_clipboard;
            let language = job.settings.language;
            thread::spawn(move || {
                if let Err(err) = show_toast(&toast_app, &monitor, &clip, auto_copied, language) {
                    eprintln!("save toast unavailable: {err}");
                }
            });
        }
    }
    if let Some(error) = error {
        report(&app, error);
    }
}

fn destroy_window_and_wait(app: &AppHandle, label: &str) {
    let handle = app.clone();
    let target = label.to_string();
    let _ = app.run_on_main_thread(move || {
        if let Some(existing) = handle.get_webview_window(&target) {
            let _ = existing.destroy();
        }
    });
    for _ in 0..25 {
        if app.get_webview_window(label).is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn show_toast(
    app: &AppHandle,
    monitor: &Monitor,
    clip: &Clip,
    auto_copied: bool,
    language: Language,
) -> Result<(), String> {
    let copied_with_events = companion_events_path(&clip.mp4_path).is_some();
    let has_actions = clip.has_keystrokes || clip.has_mouse_events;
    let context = ToastContext {
        clip_id: clip.clip_id.clone(),
        duration_ms: clip.duration_ms,
        size_bytes: clip.size_bytes,
        has_keystrokes: clip.has_keystrokes,
        keystroke_count: clip.keystroke_count,
        has_mouse_events: clip.has_mouse_events,
        mouse_event_count: clip.mouse_event_count,
        copied_with_events,
        auto_copied,
        language,
    };
    {
        let shared = app.state::<Shared>();
        shared.session.lock().unwrap().toast = Some(context);
    }
    let bounds = native::toast_bounds(monitor, has_actions || copied_with_events);
    let scale_factor = monitor.scale_factor;
    destroy_window_and_wait(app, "toast");
    let logical_w = if bounds.width > 0 {
        f64::from(bounds.width) / scale_factor
    } else {
        352.0
    };
    let window = floating(app, "toast", false)
        .content_protected(true)
        .inner_size(logical_w, 40.0)
        .build()
        .map_err(text)?;
    window
        .set_size(PhysicalSize::new(bounds.width, bounds.height))
        .map_err(text)?;
    window
        .set_position(PhysicalPosition::new(bounds.x, bounds.y))
        .map_err(text)?;
    Ok(())
}

#[tauri::command]
fn toast_context(window: WebviewWindow, shared: State<'_, Shared>) -> Result<ToastContext, String> {
    allow(&window, "toast")?;
    let session = shared.session.lock().unwrap();
    let lang = session.settings.language;
    session
        .toast
        .clone()
        .ok_or_else(|| msg(lang, "Notification has expired.", "提示信息已失效。").into())
}

#[tauri::command]
fn toast_ready(window: WebviewWindow) -> Result<(), String> {
    allow(&window, "toast")?;
    native::show_hud(&window).map_err(text)
}

#[tauri::command]
fn toast_dismiss(window: WebviewWindow, shared: State<'_, Shared>) -> Result<(), String> {
    allow(&window, "toast")?;
    shared.session.lock().unwrap().toast = None;
    window.destroy().map_err(text)
}

#[tauri::command]
fn toast_save(
    window: WebviewWindow,
    shared: State<'_, Shared>,
    clip_id: String,
) -> Result<(), String> {
    allow(&window, "toast")?;
    shared.session.lock().unwrap().toast = None;
    let app = window.app_handle().clone();
    let _ = window.destroy();
    save_dialog(&app, &clip_id).map_err(text)
}

#[tauri::command]
fn toast_annotate(
    window: WebviewWindow,
    shared: State<'_, Shared>,
    clip_id: String,
) -> Result<(), String> {
    allow(&window, "toast")?;
    shared.session.lock().unwrap().toast = None;
    let app = window.app_handle().clone();
    let _ = window.destroy();
    thread::spawn(move || {
        if let Err(err) = open_annotator(&app, &clip_id) {
            report(&app, err);
        }
    });
    Ok(())
}

fn open_annotator(app: &AppHandle, clip_id: &str) -> Result<(), String> {
    let shared = app.state::<Shared>();
    let _ = shared.ring.touch_lease(clip_id).map_err(text)?;
    let (monitor, _) = active_monitor(app, current_language(app))?;
    let logical_w = (f64::from(monitor.width) / monitor.scale_factor * 0.88).clamp(520.0, 960.0);
    let logical_h = (f64::from(monitor.height) / monitor.scale_factor * 0.88).clamp(400.0, 680.0);
    let url = format!("overlay.html?mode=annotate&clip_id={clip_id}");
    destroy_window_and_wait(app, "annotator");
    let window = WebviewWindowBuilder::new(app, "annotator", WebviewUrl::App(url.into()))
        .title("Cue")
        .decorations(true)
        .resizable(true)
        .inner_size(logical_w, logical_h)
        .min_inner_size(520.0, 400.0)
        .center()
        .visible(true)
        .build()
        .map_err(text)?;
    let _ = window.set_focus();
    Ok(())
}

#[tauri::command]
fn annotator_context(
    window: WebviewWindow,
    shared: State<'_, Shared>,
    clip_id: String,
) -> Result<AnnotatorContext, String> {
    allow(&window, "annotator")?;
    let clip = shared.ring.touch_lease(&clip_id).map_err(text)?;
    let language = shared.session.lock().unwrap().settings.language;
    Ok(AnnotatorContext {
        region_height: clip.region_height(),
        banner_height_px: clip.banner_height_px,
        clip_id: clip.clip_id,
        width: clip.width,
        height: clip.height,
        duration_ms: clip.duration_ms,
        fps: clip.fps,
        language,
        existing_count: clip.annotation_count,
        annotations: Vec::new(),
    })
}

#[tauri::command]
fn annotator_video(
    window: WebviewWindow,
    shared: State<'_, Shared>,
    clip_id: String,
) -> Result<tauri::ipc::Response, String> {
    allow(&window, "annotator")?;
    let clip = shared.ring.touch_lease(&clip_id).map_err(text)?;
    let bytes = fs::read(&clip.mp4_path).map_err(text)?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
async fn annotator_apply(
    window: WebviewWindow,
    shared: State<'_, Shared>,
    clip_id: String,
    annotations: Vec<Annotation>,
) -> Result<(), String> {
    allow(&window, "annotator")?;
    if annotations.len() > 200 {
        return Err("Too many annotations (max 200).".into());
    }
    let total_points: usize = annotations.iter().map(|a| a.points.len()).sum();
    if total_points > 50_000 {
        return Err("Annotation path data exceeds limit.".into());
    }
    let ring = shared.ring.clone();
    let settings = shared.session.lock().unwrap().settings.clone();
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let mut clip = ring.touch_lease(&clip_id).map_err(text)?;
        if annotations.is_empty() {
            return Ok(());
        }
        let events_path = ring.path(&clip_id, "events.json");
        let region_h = clip.region_height();
        let mut log = companion_events_path(&clip.mp4_path)
            .and_then(|p| load_keylog(&p).ok())
            .unwrap_or_else(|| KeystrokeLog {
                clip_id: clip_id.clone(),
                started_at_ms: clip.created_at_ms,
                capture_keyboard: clip.has_keystrokes,
                capture_mouse: clip.has_mouse_events,
                video_width: clip.width,
                video_height: region_h,
                encoded_width: clip.width,
                encoded_height: clip.height,
                banner_height_px: clip.banner_height_px,
                banner_position: if clip.banner_height_px > 0 {
                    "bottom".into()
                } else {
                    "none".into()
                },
                coordinate_system: CoordinateSystem::default(),
                events: Vec::new(),
                summary_lines: Vec::new(),
                annotations: Vec::new(),
            });
        reconcile_log_geometry(&mut log, clip.width, clip.height, clip.banner_height_px);
        let id_offset = log.annotations.len();
        let mut normalized = annotations;
        for (idx, ann) in normalized.iter_mut().enumerate() {
            ann.id = id_offset + idx + 1;
        }
        normalize_annotations_for_region(&mut normalized, log.video_width, log.video_height);

        let exe = ffmpeg::resolve().map_err(text)?;
        let ass_path = ring.path(&clip_id, "ann.ass");
        let ann_mp4 = ring.path(&clip_id, "ann.mp4");
        let bak_mp4 = ring.path(&clip_id, "bak.mp4");
        let _ = fs::remove_file(&ass_path);
        let _ = fs::remove_file(&ann_mp4);
        let _ = fs::remove_file(&bak_mp4);

        let script = generate_annotations_ass(&normalized, clip.width, clip.height, clip.duration_ms);
        fs::write(&ass_path, script).map_err(text)?;
        let out_fps = clip.fps.max(10);
        let crf = settings.encoding().crf;
        let output = ffmpeg::command(&exe)
            .args(ffmpeg::render_annotations_args(
                &clip.mp4_path,
                &ass_path,
                crf,
                out_fps,
                &ann_mp4,
            ))
            .output()
            .map_err(text)?;
        let _ = fs::remove_file(&ass_path);
        if !output.status.success() {
            let _ = fs::remove_file(&ann_mp4);
            return Err(format!(
                "FFmpeg failed while burning annotations: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }

        fs::rename(&clip.mp4_path, &bak_mp4).map_err(text)?;
        if let Err(err) = fs::rename(&ann_mp4, &clip.mp4_path) {
            let _ = fs::rename(&bak_mp4, &clip.mp4_path);
            let _ = fs::remove_file(&ann_mp4);
            return Err(err.to_string());
        }
        let _ = fs::remove_file(&bak_mp4);

        let poster_out = ffmpeg::command(&exe)
            .args(ffmpeg::poster_args(&clip.mp4_path, &clip.poster_path))
            .output()
            .map_err(text);
        if let Ok(out) = poster_out {
            if !out.status.success() {
                eprintln!("poster refresh failed after annotation");
            }
        }

        let ann_lines = summarize_annotations(&normalized);
        log.annotations.extend(normalized);
        log.summary_lines.extend(ann_lines);
        save_keylog(&log, &events_path).map_err(text)?;

        clip.fps = out_fps;
        clip.size_bytes = fs::metadata(&clip.mp4_path).map_err(text)?.len();
        clip.annotation_count = log.annotations.len();
        if settings.auto_copy_clipboard {
            let paths = clip_copy_paths(&clip);
            if let Ok(seq) = native::clipboard_copy_files(&paths) {
                clip.clipboard_seq = seq;
            }
        }
        ring.update(&clip).map_err(text)?;

        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(w) = handle.get_webview_window("annotator") {
                let _ = w.destroy();
            }
        });
        if let Ok((monitor, _)) = active_monitor(&app, settings.language) {
            let _ = show_toast(&app, &monitor, &clip, settings.auto_copy_clipboard, settings.language);
        }
        Ok(())
    })
    .await
    .map_err(text)??;
    Ok(())
}

#[tauri::command]
fn annotator_close(window: WebviewWindow) -> Result<(), String> {
    allow(&window, "annotator")?;
    window.destroy().map_err(text)
}

#[tauri::command]
fn toast_copy_keys(
    window: WebviewWindow,
    shared: State<'_, Shared>,
    clip_id: String,
) -> Result<(), String> {
    allow(&window, "toast")?;
    let lang = shared.session.lock().unwrap().settings.language;
    let mut clip = shared.ring.touch_lease(&clip_id).map_err(text)?;
    let path = companion_events_path(&clip.mp4_path)
        .ok_or_else(|| msg(lang, "No companion interaction events file.", "没有关联的交互记录文件。").to_string())?;
    let log = load_keylog(&path).map_err(text)?;
    let summary = format_summary_text(&log);
    clip.clipboard_seq = native::clipboard_copy_text(&summary).map_err(text)?;
    shared.ring.update(&clip).map_err(text)
}

fn clip_copy_paths(clip: &Clip) -> Vec<PathBuf> {
    let mut paths = vec![clip.mp4_path.clone()];
    if let Some(events) = companion_events_path(&clip.mp4_path) {
        paths.push(events);
    }
    paths
}

fn discard_parts(ring: &Ring, clip: &Clip) {
    let _ = fs::remove_file(ring.path(&clip.clip_id, "part.mp4"));
    let _ = fs::remove_file(&clip.poster_path);
    let _ = fs::remove_file(ring.path(&clip.clip_id, "events.json"));
    let _ = fs::remove_file(ring.path(&clip.clip_id, "keys.json"));
}

fn publish(job: &Job, ring: &Ring, mut clip: Clip) -> Result<Clip, String> {
    let lang = job.settings.language;
    if let Err(error) = ring.publish(&clip) {
        discard_parts(ring, &clip);
        return Err(if lang == Language::Zh {
            format!("无法发布录屏：{error}")
        } else {
            format!("Failed to publish clip: {error}")
        });
    }
    let mut errors = Vec::new();
    if let Some(target) = job.settings.auto_save_target() {
        match save_clip_to_path(&clip, target) {
            Ok(path) => clip.saved_path = Some(path),
            Err(error) => errors.push(if lang == Language::Zh {
                format!("另存失败：{error}")
            } else {
                format!("Failed to save copy: {error}")
            }),
        }
    }
    if job.settings.auto_copy_clipboard {
        let paths = clip_copy_paths(&clip);
        match native::clipboard_copy_files(&paths) {
            Ok(sequence) => clip.clipboard_seq = sequence,
            Err(error) => errors.push(if lang == Language::Zh {
                format!("复制录屏失败：{error}")
            } else {
                format!("Failed to copy clip: {error}")
            }),
        }
    }
    if let Err(error) = ring.update(&clip) {
        errors.push(if lang == Language::Zh {
            format!("无法更新录屏信息：{error}")
        } else {
            format!("Failed to update clip metadata: {error}")
        });
    }
    if let Err(error) = ring.gc(now_ms(), native::clipboard_sequence(), false) {
        errors.push(if lang == Language::Zh {
            format!("缓存清理失败：{error}")
        } else {
            format!("Cache cleanup failed: {error}")
        });
    }
    if errors.is_empty() {
        Ok(clip)
    } else {
        Err(errors.join(" · "))
    }
}

fn save_dialog(app: &AppHandle, id: &str) -> io::Result<()> {
    let shared = app.state::<Shared>();
    let mut session = shared.session.lock().unwrap();
    let lang = session.settings.language;
    if session.save_dialog_open {
        return Err(io::Error::other(msg(
            lang,
            "A Save As dialog is already open.",
            "已有另存为对话框在打开。",
        )));
    }
    let clip = shared.ring.touch_lease(id)?;
    session.save_dialog_open = true;
    drop(session);
    let handle = app.clone();
    app.dialog()
        .file()
        .set_title(msg(lang, "Save Recording", "另存录屏"))
        .add_filter(msg(lang, "MP4 Video", "MP4 视频"), &["mp4"])
        .set_file_name(format!("cue-{}.mp4", clip.created_at_ms))
        .save_file(move |target| {
            thread::spawn(move || {
                let shared = handle.state::<Shared>();
                let result = (|| -> Result<(), String> {
                    if let Some(target) = target {
                        let target = target.into_path().map_err(text)?;
                        let target = if target.extension().is_none() {
                            target.with_extension("mp4")
                        } else {
                            target
                        };
                        let saved_path = save_clip_to_path(&clip, &target).map_err(text)?;
                        let _session = shared.session.lock().unwrap();
                        let mut current = shared.ring.get(&clip.clip_id).map_err(text)?;
                        current.saved_path = Some(saved_path);
                        shared.ring.update(&current).map_err(text)?;
                    }
                    Ok(())
                })();
                shared.session.lock().unwrap().save_dialog_open = false;
                if let Err(error) = result {
                    let message = if lang == Language::Zh {
                        format!("另存录屏失败：{error}")
                    } else {
                        format!("Failed to save recording: {error}")
                    };
                    report(&handle, message);
                }
            });
        });
    Ok(())
}

fn purge(app: &AppHandle) -> io::Result<usize> {
    let shared = app.state::<Shared>();
    let session = shared.session.lock().unwrap();
    if session.recording.is_some() {
        return Err(io::Error::other(msg(
            session.settings.language,
            "Cache can be purged after recording finishes.",
            "录制完成后可清理缓存。",
        )));
    }
    shared.ring.gc(now_ms(), native::clipboard_sequence(), true)
}

fn request(app: &AppHandle, message: IpcRequest) -> IpcResponse {
    let shared = app.state::<Shared>();
    let result = (|| -> io::Result<IpcResponse> {
        Ok(match message {
            IpcRequest::Ping => {
                let session = shared.session.lock().unwrap();
                let clips = shared.ring.list()?;
                IpcResponse::Status(Box::new(Status {
                    version: env!("CARGO_PKG_VERSION").into(),
                    state: session.state(),
                    settings: session.settings.clone(),
                    hotkey: session.settings.hotkey.clone(),
                    clipboard_seq: native::clipboard_sequence(),
                    cache_count: clips.len(),
                    cache_bytes: clips
                        .iter()
                        .fold(0u64, |sum, clip| sum.saturating_add(clip.size_bytes)),
                    error: session.error.clone(),
                }))
            }
            IpcRequest::WakeOverlay => {
                let lang = shared.session.lock().unwrap().settings.language;
                #[cfg(target_os = "linux")]
                if matches!(
                    ffmpeg::detect_display_session(),
                    ffmpeg::DisplaySession::Wayland
                ) {
                    return Ok(IpcResponse::error(
                        "unsupported_wayland",
                        msg(
                            lang,
                            "Current session is Wayland. Screen capture requires X11.",
                            "当前会话是 Wayland。此版本需要 X11 才能录屏。",
                        ),
                    ));
                }
                if shared.session.lock().unwrap().recording.is_some() {
                    return Ok(IpcResponse::error(
                        "busy",
                        msg(
                            lang,
                            "Recording in progress. Please stop it first.",
                            "正在录制。请先停止当前录制。",
                        ),
                    ));
                }
                queue_wake(app);
                IpcResponse::Ok
            }
            IpcRequest::StopRecording => {
                if signal(app, STOP) {
                    IpcResponse::Ok
                } else {
                    let lang = shared.session.lock().unwrap().settings.language;
                    IpcResponse::error(
                        "not_recording",
                        msg(lang, "No active recording.", "当前没有正在进行的录制。"),
                    )
                }
            }
            IpcRequest::CancelRecording => {
                if signal(app, CANCEL) {
                    IpcResponse::Ok
                } else {
                    let lang = shared.session.lock().unwrap().settings.language;
                    IpcResponse::error(
                        "not_recording",
                        msg(lang, "No active recording.", "当前没有正在进行的录制。"),
                    )
                }
            }
            IpcRequest::ListClips { limit } => {
                let _session = shared.session.lock().unwrap();
                IpcResponse::Clips(
                    shared
                        .ring
                        .list()?
                        .into_iter()
                        .take(limit.min(12))
                        .collect(),
                )
            }
            IpcRequest::TouchClipLease { clip_id } => {
                let _session = shared.session.lock().unwrap();
                IpcResponse::Clip(shared.ring.touch_lease(&clip_id)?)
            }
            IpcRequest::CopyClip { clip_id, mode } => {
                let lang = {
                    let session = shared.session.lock().unwrap();
                    session.settings.language
                };
                let _session = shared.session.lock().unwrap();
                let mut clip = shared.ring.touch_lease(&clip_id)?;
                clip.clipboard_seq = match mode {
                    CopyMode::File => native::clipboard_copy_files(&clip_copy_paths(&clip))?,
                    CopyMode::PathText => {
                        native::clipboard_copy(&clip.mp4_path, CopyMode::PathText)?
                    }
                    CopyMode::Keystrokes => {
                        let path = companion_events_path(&clip.mp4_path).ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::NotFound,
                                msg(
                                    lang,
                                    "No companion interaction events file.",
                                    "没有关联的交互记录文件。",
                                ),
                            )
                        })?;
                        let log = load_keylog(&path)?;
                        native::clipboard_copy_text(&format_summary_text(&log))?
                    }
                };
                shared.ring.update(&clip)?;
                IpcResponse::Ok
            }
            IpcRequest::TriggerNativeSaveDialog { clip_id } => {
                save_dialog(app, &clip_id)?;
                IpcResponse::Ok
            }
            IpcRequest::OpenAnnotator { clip_id } => {
                open_annotator(app, &clip_id).map_err(io::Error::other)?;
                IpcResponse::Ok
            }
            IpcRequest::SetLanguage { language } => {
                let (hotkey, recording) = {
                    let mut session = shared.session.lock().unwrap();
                    session.settings.language = language;
                    session.settings.save(&shared.settings_file)?;
                    (session.settings.hotkey.clone(), session.recording.is_some())
                };
                refresh_tray(app, language, &hotkey, recording);
                IpcResponse::Ok
            }
            IpcRequest::PurgeExpired => IpcResponse::Purged(purge(app)?),
        })
    })();
    result.unwrap_or_else(|error| IpcResponse::error("operation_failed", error.to_string()))
}

fn hotkey(app: &AppHandle) {
    if !signal(app, STOP) {
        queue_wake(app);
    }
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    let settings_file = settings_path()?;
    let settings = Settings::load(&settings_file).unwrap_or_else(|error| {
        eprintln!("failed to load settings: {error}");
        Settings::default()
    });
    let ring = Ring::open(ring_path()?)?;
    if let Err(error) = ring.gc(now_ms(), native::clipboard_sequence(), false) {
        eprintln!("cache gc failed: {error}");
    }
    app.manage(Shared {
        session: Mutex::new(Session {
            settings: settings.clone(),
            selection: None,
            recording: None,
            toast: None,
            generation: 0,
            idle_since: Instant::now(),
            error: None,
            save_dialog_open: false,
        }),
        settings_file,
        ring,
    });
    let lang = settings.language;
    let menu = build_tray_menu(app.handle(), lang, &settings.hotkey)?;
    let mut tray = TrayIconBuilder::with_id("clipper")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("Cue")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "wake" => queue_wake(app),
            "stop" => {
                signal(app, STOP);
            }
            "cancel" => {
                if !signal(app, CANCEL) {
                    cancel_selection_native(app);
                }
            }
            "purge" => {
                let app = app.clone();
                thread::spawn(move || {
                    if let Err(error) = purge(&app) {
                        report(&app, error.to_string());
                    }
                });
            }
            "quit" => {
                signal(app, CANCEL);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: tauri::tray::MouseButton::Left,
                button_state: tauri::tray::MouseButtonState::Up,
                ..
            } = event
            {
                hotkey(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    if let Err(error) = app.global_shortcut().register(settings.hotkey.as_str()) {
        let message = if lang == Language::Zh {
            format!("无法注册快捷键 {}：{error}", settings.hotkey)
        } else {
            format!("Failed to register hotkey {}: {error}", settings.hotkey)
        };
        report(app.handle(), message);
    }
    let endpoint = Endpoint::current()?;
    let handle = app.handle().clone();
    thread::spawn(move || {
        if let Err(error) = endpoint.serve(|message| request(&handle, message)) {
            let lang = current_language(&handle);
            let message = if lang == Language::Zh {
                format!("本地连接不可用：{error}")
            } else {
                format!("Local IPC unavailable: {error}")
            };
            report(&handle, message);
        }
    });
    let handle = app.handle().clone();
    thread::spawn(move || {
        let mut last_gc = Instant::now();
        loop {
            thread::sleep(Duration::from_secs(5));
            let shared = handle.state::<Shared>();
            let session = shared.session.lock().unwrap();
            if session.state() == DaemonState::Idle && session.idle_since.elapsed() >= KEEP_WARM {
                if let Some(window) = handle.get_webview_window("overlay") {
                    let _ = window.destroy();
                }
            }
            if last_gc.elapsed() >= KEEP_WARM && session.recording.is_none() {
                if let Err(error) = shared
                    .ring
                    .gc(now_ms(), native::clipboard_sequence(), false)
                {
                    eprintln!("cache gc failed: {error}");
                }
                last_gc = Instant::now();
            }
        }
    });
    Ok(())
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|_, _, _| {}))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _, event| {
                    if event.state() == ShortcutState::Pressed {
                        hotkey(app);
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            overlay_context,
            overlay_ready,
            set_language,
            cancel_selection,
            microphones,
            pick_save_target,
            start_recording,
            hud_ready,
            hud_action,
            toast_context,
            toast_ready,
            toast_save,
            toast_annotate,
            toast_copy_keys,
            toast_dismiss,
            annotator_context,
            annotator_video,
            annotator_apply,
            annotator_close
        ])
        .setup(setup)
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|app, event| match event {
            tauri::RunEvent::ExitRequested {
                api, code: None, ..
            } => api.prevent_exit(),
            tauri::RunEvent::Exit => {
                signal(app, CANCEL);
            }
            _ => {}
        }),
        Err(error) => {
            eprintln!("Cue daemon failed to start: {error}");
            std::process::exit(1);
        }
    }
}
