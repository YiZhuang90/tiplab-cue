use clipper_core::{
    ffmpeg::{self, Capture, Device},
    geometry::{Monitor, PhysicalRect},
    ipc::CopyMode,
};
use std::{
    io,
    path::{Path, PathBuf},
    process::{Child, Command},
};

#[derive(Clone, Debug)]
pub struct InputCaptureConfig {
    pub capture_keyboard: bool,
    pub capture_mouse: bool,
    pub live_laser: bool,
    pub ignore_hotkey: String,
    pub rect: PhysicalRect,
    pub video_width: u32,
    pub video_height: u32,
    pub scale_factor: f64,
}

#[derive(Clone, Debug, Default)]
pub struct CaptureResult {
    pub events: Vec<clipper_core::keylog::KeyEvent>,
    pub annotations: Vec<clipper_core::keylog::Annotation>,
    pub hook_started: Option<std::time::Instant>,
    pub hook_started_wall_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

pub fn strips(rect: PhysicalRect, monitor: &Monitor) -> Vec<Bounds> {
    let (left, top, width, height) = (rect.x, rect.y, rect.width, rect.height);
    let (right, bottom) = (left + width as i32, top + height as i32);
    let (max_x, max_y) = (
        monitor.x + monitor.width as i32,
        monitor.y + monitor.height as i32,
    );
    [
        (
            top - 4 >= monitor.y,
            Bounds {
                x: left,
                y: top - 4,
                width,
                height: 2,
            },
        ),
        (
            bottom + 4 <= max_y,
            Bounds {
                x: left,
                y: bottom + 2,
                width,
                height: 2,
            },
        ),
        (
            left - 4 >= monitor.x,
            Bounds {
                x: left - 4,
                y: top,
                width: 2,
                height,
            },
        ),
        (
            right + 4 <= max_x,
            Bounds {
                x: right + 2,
                y: top,
                width: 2,
                height,
            },
        ),
    ]
    .into_iter()
    .filter_map(|(fits, bounds)| (cfg!(windows) || fits).then_some(bounds))
    .collect()
}

pub fn hud_bounds(
    rect: PhysicalRect,
    monitor: &Monitor,
    mic: bool,
    input_live: bool,
    live_laser: bool,
) -> Option<Bounds> {
    let logical_w = (244.0_f64
        + if mic { 84.0 } else { 0.0 }
        + if input_live { 156.0 } else { 0.0 }
        + if live_laser { 64.0 } else { 0.0 })
    .min((f64::from(monitor.width) / monitor.scale_factor - 16.0).max(200.0));
    let width = (logical_w * monitor.scale_factor).ceil() as u32;
    let height = (32.0 * monitor.scale_factor).ceil() as u32;
    if width > monitor.width {
        return None;
    }
    let bottom = rect.y + rect.height as i32 + 8;
    let top = rect.y - height as i32 - 8;
    let right = rect.x + rect.width as i32 - width as i32;
    let x = right.clamp(monitor.x, monitor.x + (monitor.width - width) as i32);
    let y = if bottom + height as i32 <= monitor.y + monitor.height as i32 {
        bottom
    } else if top >= monitor.y {
        top
    } else {
        return None;
    };
    Some(Bounds {
        x,
        y,
        width,
        height,
    })
}

pub fn toast_bounds(monitor: &Monitor, has_keystrokes: bool) -> Bounds {
    let logical_w = if has_keystrokes { 512.0 } else { 436.0 };
    let width = (logical_w * monitor.scale_factor)
        .ceil()
        .min(f64::from(monitor.width) - 24.0)
        .max(240.0) as u32;
    let height = (40.0 * monitor.scale_factor).ceil() as u32;
    let margin_x = (16.0 * monitor.scale_factor).round() as i32;
    let margin_y = (56.0 * monitor.scale_factor).round() as i32;
    let x = (monitor.x + monitor.width as i32 - width as i32 - margin_x)
        .clamp(monitor.x, monitor.x + (monitor.width.saturating_sub(width)) as i32);
    let y = (monitor.y + monitor.height as i32 - height as i32 - margin_y)
        .clamp(monitor.y, monitor.y + (monitor.height.saturating_sub(height)) as i32);
    Bounds {
        x,
        y,
        width,
        height,
    }
}

pub fn devices(exe: &Path) -> io::Result<Vec<Device>> {
    #[cfg(windows)]
    {
        let output = ffmpeg::command(exe)
            .args([
                "-hide_banner",
                "-list_devices",
                "true",
                "-f",
                "dshow",
                "-i",
                "dummy",
            ])
            .output()?;
        Ok(ffmpeg::parse_dshow_devices(&String::from_utf8_lossy(
            &output.stderr,
        )))
    }
    #[cfg(target_os = "macos")]
    {
        Ok(avfoundation_devices(exe)?.1)
    }
    #[cfg(target_os = "linux")]
    {
        let output = ffmpeg::command(exe)
            .args(["-hide_banner", "-sources", "pulse"])
            .output()?;
        let mut devices = vec![Device {
            id: "default".into(),
            name: "System Default Microphone".into(),
        }];
        let log = String::from_utf8_lossy(&output.stdout);
        for line in log.lines() {
            let label = line.trim().trim_start_matches('*').trim();
            let Some((id, name)) = label.split_once(" [") else {
                continue;
            };
            if id.is_empty() || id.ends_with(".monitor") || id.chars().any(char::is_whitespace) {
                continue;
            }
            devices.push(Device {
                id: id.into(),
                name: name.trim_end_matches(']').into(),
            });
        }
        Ok(devices)
    }
}

#[cfg(target_os = "macos")]
fn avfoundation_devices(exe: &Path) -> io::Result<(Vec<Device>, Vec<Device>)> {
    let output = ffmpeg::command(exe)
        .args([
            "-hide_banner",
            "-list_devices",
            "true",
            "-f",
            "avfoundation",
            "-i",
            "",
        ])
        .output()?;
    Ok(ffmpeg::parse_avfoundation_devices(
        &String::from_utf8_lossy(&output.stderr),
    ))
}

#[cfg(windows)]
#[path = "native/windows.rs"]
mod platform;

#[cfg(unix)]
#[path = "native/unix.rs"]
mod platform;

pub use platform::{
    attach_child, capture, clipboard_copy, clipboard_copy_files, clipboard_copy_text,
    clipboard_sequence, flush_selection_hide, hide_borders, prepare_child, previous_foreground,
    restore_foreground, show_borders, show_hud, KeystrokeRecorder,
};
