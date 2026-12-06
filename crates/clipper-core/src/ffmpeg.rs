use crate::{
    config::Encoding,
    geometry::{scaled_size, PhysicalRect},
};
use serde::Serialize;
use std::{
    env,
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    process::Command,
};

pub const KEYLOG_BANNER_HEIGHT: u32 = 76;
pub const VIDEO_PROBE_KEY: &str = "clipper.vframe";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Capture {
    Dda { adapter: u32, output: u32 },
    Gdi,
    AvFoundation { screen: u32 },
    X11 { display: String },
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "session", rename_all = "snake_case")]
pub enum DisplaySession {
    Wayland,
    X11 { display: String },
    Unavailable,
}

pub fn display_session(
    session: Option<&str>,
    wayland: Option<&str>,
    display: Option<&str>,
) -> DisplaySession {
    let is = |name| session.is_some_and(|value| value.eq_ignore_ascii_case(name));
    if is("wayland") || (!is("x11") && wayland.is_some_and(|value| !value.is_empty())) {
        DisplaySession::Wayland
    } else if let Some(display) = display.filter(|value| !value.is_empty()) {
        DisplaySession::X11 {
            display: display.into(),
        }
    } else {
        DisplaySession::Unavailable
    }
}

pub fn detect_display_session() -> DisplaySession {
    display_session(
        env::var("XDG_SESSION_TYPE").ok().as_deref(),
        env::var("WAYLAND_DISPLAY").ok().as_deref(),
        env::var("DISPLAY").ok().as_deref(),
    )
}

pub fn command(executable: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(executable);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = &mut command;
    command
}

pub fn resolve() -> io::Result<PathBuf> {
    let filename = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let mut candidates = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(filename));
        }
    }
    if let Some(path) = env::var_os("LLM_CLIPPER_FFMPEG") {
        candidates.push(path.into());
    }
    candidates.push(filename.into());
    candidates
        .into_iter()
        .find(|candidate| {
            command(candidate)
                .arg("-version")
                .output()
                .is_ok_and(|result| result.status.success())
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "FFmpeg executable not found"))
}

fn args<const N: usize>(values: [&str; N]) -> Vec<OsString> {
    values.into_iter().map(Into::into).collect()
}

pub fn recording_args(
    capture: &Capture,
    rect: PhysicalRect,
    encoding: Encoding,
    mic: Option<&str>,
    seconds: u32,
    path: &Path,
) -> Vec<OsString> {
    let fps = encoding.fps.to_string();
    let dimensions = format!("{}x{}", rect.width, rect.height);
    let (width, height) = scaled_size(
        rect.width,
        rect.height,
        encoding.max_edge,
        encoding.scale_percent,
    );
    let mut filter = Vec::new();
    let mut command = args([
        "-hide_banner",
        "-nostats",
        "-loglevel",
        "warning",
        "-progress",
        "pipe:1",
        "-n",
    ]);
    let mut hardware_source = None;
    let dshow_first =
        mic.is_some() && matches!(capture, Capture::Dda { adapter: 0, .. } | Capture::Gdi);
    if let Some(mic) = mic.filter(|_| dshow_first) {
        command.extend(args([
            "-thread_queue_size",
            "512",
            "-f",
            "dshow",
            "-audio_buffer_size",
            "50",
            "-i",
            &format!("audio={mic}"),
        ]));
    }
    match capture {
        Capture::Dda { adapter, output } => {
            let input = format!("ddagrab=output_idx={output}:framerate={fps}:offset_x={}:offset_y={}:video_size={dimensions}:draw_mouse=1:output_fmt=bgra:allow_fallback=1", rect.rel_x, rect.rel_y);
            if *adapter == 0 {
                command.extend(args([
                    "-thread_queue_size",
                    "512",
                    "-f",
                    "lavfi",
                    "-i",
                    &input,
                ]));
            } else {
                // lavfi's input graph does not receive -filter_hw_device.
                command.extend(args([
                    "-init_hw_device",
                    &format!("d3d11va=clipper:{adapter}"),
                    "-filter_hw_device",
                    "clipper",
                ]));
                hardware_source = Some(input);
            }
            filter.extend(["hwdownload".into(), "format=bgra".into()]);
        }
        Capture::Gdi => command.extend(args([
            "-thread_queue_size",
            "512",
            "-f",
            "gdigrab",
            "-framerate",
            &fps,
            "-offset_x",
            &rect.x.to_string(),
            "-offset_y",
            &rect.y.to_string(),
            "-video_size",
            &dimensions,
            "-draw_mouse",
            "1",
            "-i",
            "desktop",
        ])),
        Capture::AvFoundation { screen } => {
            command.extend(args([
                "-thread_queue_size",
                "512",
                "-f",
                "avfoundation",
                "-capture_cursor",
                "1",
                "-framerate",
                &fps,
                "-i",
                &format!("{screen}:{}", mic.unwrap_or("none")),
            ]));
            filter.push(format!(
                "crop={}:{}:{}:{}",
                rect.width, rect.height, rect.rel_x, rect.rel_y
            ));
        }
        Capture::X11 { display } => command.extend(args([
            "-thread_queue_size",
            "512",
            "-f",
            "x11grab",
            "-framerate",
            &fps,
            "-video_size",
            &dimensions,
            "-i",
            &format!("{display}+{},{}", rect.x, rect.y),
        ])),
    }
    if let Some(mic) = mic {
        match capture {
            Capture::Dda { .. } | Capture::Gdi if !dshow_first => command.extend(args([
                "-thread_queue_size",
                "512",
                "-f",
                "dshow",
                "-audio_buffer_size",
                "50",
                "-i",
                &format!("audio={mic}"),
            ])),
            Capture::Dda { .. } | Capture::Gdi => {}
            Capture::X11 { .. } => command.extend(args([
                "-thread_queue_size",
                "512",
                "-f",
                "pulse",
                "-i",
                mic,
            ])),
            Capture::AvFoundation { .. } => {}
        }
    }
    filter.push(format!(
        "metadata=mode=add:key={VIDEO_PROBE_KEY}:value=1,metadata=mode=print:key={VIDEO_PROBE_KEY}:direct=1:file='pipe\\:2'"
    ));
    if (width, height) != (rect.width, rect.height) {
        filter.push(format!("scale={width}:{height}:flags=bicubic"));
    }
    filter.push("format=yuv420p".into());
    let filters = filter.join(",");
    let targeted_hardware = hardware_source.is_some();
    if let Some(source) = hardware_source {
        command.extend(args([
            "-filter_complex",
            &format!("{source},{filters}[capture]"),
            "-map",
            "[capture]",
        ]));
    } else {
        let video_map = if dshow_first { "1:v:0" } else { "0:v:0" };
        command.extend(args(["-map", video_map, "-vf", &filters]));
    }
    if mic.is_some() {
        let mapping = if dshow_first
            || targeted_hardware
            || matches!(capture, Capture::AvFoundation { .. })
        {
            "0:a:0"
        } else {
            "1:a:0"
        };
        command.extend(args([
            "-map",
            mapping,
            "-af",
            "aresample=async=1:first_pts=0,astats=metadata=1:reset=1:length=0.06,ametadata=mode=print:key=lavfi.astats.Overall.RMS_level:direct=1:file='pipe\\:2'",
            "-c:a",
            "aac",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-b:a",
            "24k",
        ]));
    } else {
        command.push("-an".into());
    }
    // Zero x264 lookahead/B-frames when recording a live mic so FFmpeg's scheduler does
    // not stall pulling dshow audio behind a 2s video lookahead buffer or drop tail audio.
    let (bframes, x264_params) = if mic.is_some() {
        ("0", "rc-lookahead=0:sync-lookahead=0".to_string())
    } else {
        ("2", format!("rc-lookahead={}", (u32::from(encoding.fps) * 2).max(2)))
    };
    command.extend(args([
        "-fps_mode",
        "cfr",
        "-c:v",
        "libx264",
        "-preset",
        "slow",
        "-crf",
        &encoding.crf.to_string(),
        "-g",
        &(u32::from(encoding.fps) * 10).to_string(),
        "-bf",
        bframes,
        "-threads",
        "2",
        "-x264-params",
        &x264_params,
    ]));
    if let Some(rate) = encoding.max_bitrate_kbps {
        command.extend(args([
            "-maxrate",
            &format!("{rate}k"),
            "-bufsize",
            &format!("{}k", u64::from(rate) * 6),
        ]));
    }
    command.extend(args([
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-t",
        &seconds.to_string(),
        "-f",
        "matroska",
    ]));
    command.push(path.into());
    command
}

pub fn remux_args(input: &Path, output: &Path) -> Vec<OsString> {
    let mut command = args(["-y", "-hide_banner", "-loglevel", "warning", "-i"]);
    command.push(input.into());
    command.extend(args(["-c", "copy", "-movflags", "+faststart"]));
    command.push(output.into());
    command
}

pub fn escape_ass_filter_path(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut out = String::with_capacity(raw.len() + 8);
    for ch in raw.chars() {
        match ch {
            ':' => out.push_str("\\:"),
            '\'' => out.push_str("\\'"),
            '[' | ']' | ',' | ';' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn append_x264_fast_encode(command: &mut Vec<OsString>, crf: u8) {
    command.extend(args([
        "-c:v",
        "libx264",
        "-preset",
        "fast",
        "-crf",
        &crf.to_string(),
        "-threads",
        "2",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-c:a",
        "copy",
        "-movflags",
        "+faststart",
    ]));
}

pub fn render_recording_overlays_args(
    input: &Path,
    banner_ass: Option<&Path>,
    annotations_ass: Option<&Path>,
    crf: u8,
    fps: Option<u8>,
    output: &Path,
) -> Vec<OsString> {
    let mut filters = Vec::new();
    if let Some(fps) = fps {
        filters.push(format!("fps={}", fps.max(1)));
    }
    if let Some(banner) = banner_ass {
        let escaped_ass = escape_ass_filter_path(banner);
        filters.push(format!(
            "pad=iw:ih+{h}:0:0:color=black,ass=filename='{escaped_ass}'",
            h = KEYLOG_BANNER_HEIGHT
        ));
    }
    if let Some(ann) = annotations_ass {
        let escaped_ass = escape_ass_filter_path(ann);
        filters.push(format!("ass=filename='{escaped_ass}'"));
    }
    filters.push("format=yuv420p".into());
    let vf = filters.join(",");
    let mut command = args(["-y", "-hide_banner", "-loglevel", "warning", "-i"]);
    command.push(input.into());
    command.extend(args(["-vf", &vf]));
    append_x264_fast_encode(&mut command, crf);
    command.push(output.into());
    command
}

pub fn render_keylog_banner_args(
    input: &Path,
    ass_path: &Path,
    crf: u8,
    output: &Path,
) -> Vec<OsString> {
    render_recording_overlays_args(input, Some(ass_path), None, crf, None, output)
}

pub fn render_annotations_args(
    input: &Path,
    ass_path: &Path,
    crf: u8,
    fps: u8,
    output: &Path,
) -> Vec<OsString> {
    render_recording_overlays_args(input, None, Some(ass_path), crf, Some(fps), output)
}

pub fn parse_audio_level_line(line: &str) -> Option<u8> {
    let raw = line.trim().strip_prefix("lavfi.astats.Overall.RMS_level=")?;
    if raw.eq_ignore_ascii_case("-inf") || raw.eq_ignore_ascii_case("nan") {
        return Some(0);
    }
    let db: f32 = raw.parse().ok()?;
    if !db.is_finite() {
        return Some(0);
    }
    let normalized = ((db + 55.0) / 49.0).clamp(0.0, 1.0);
    Some((normalized * 100.0).round() as u8)
}

pub fn parse_metadata_frame_header(line: &str) -> Option<(u64, f64)> {
    let trimmed = line.trim();
    if !trimmed.starts_with("frame:") {
        return None;
    }
    let frame_no = trimmed
        .split_whitespace()
        .next()?
        .strip_prefix("frame:")?
        .parse::<u64>()
        .ok()?;
    let pts_str = trimmed
        .split_whitespace()
        .find_map(|tok| tok.strip_prefix("pts_time:"))?;
    let pts_sec = pts_str.parse::<f64>().ok()?;
    pts_sec.is_finite().then_some((frame_no, pts_sec))
}

pub fn is_video_probe_marker(line: &str) -> bool {
    line.trim() == "clipper.vframe=1"
}

pub fn is_audio_metadata_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with("lavfi.astats.")
        || is_video_probe_marker(trimmed)
        || (trimmed.starts_with("frame:") && trimmed.contains("pts_time:"))
}

/// Tracks live FFmpeg `metadata=print` lines on stderr to estimate the wall-clock offset
/// of video frame 0 relative to process spawn using `min(wall - pts_time)` over the first ~2s.
#[derive(Clone, Debug, Default)]
pub struct VideoProbeTracker {
    pending_header: Option<(u64, f64, i64)>,
    first_filter_pts_us: Option<i64>,
    min_origin_us: Option<i64>,
    sample_count: usize,
}

impl VideoProbeTracker {
    pub fn clear_pending(&mut self) {
        self.pending_header = None;
    }

    /// Feed a trimmed stderr line captured at `wall_us_rel` microseconds after `spawn`.
    /// Returns `true` if the line is a metadata probe line that should not enter error logs.
    pub fn feed_line(&mut self, line: &str, wall_us_rel: i64) -> bool {
        if let Some((frame_no, pts_sec)) = parse_metadata_frame_header(line) {
            self.pending_header = Some((frame_no, pts_sec, wall_us_rel));
            return true;
        }
        if is_video_probe_marker(line) {
            if let Some((_frame_no, pts_sec, hdr_wall_us)) = self.pending_header.take() {
                let pts_us = (pts_sec * 1_000_000.0).round() as i64;
                if self.first_filter_pts_us.is_none() {
                    self.first_filter_pts_us = Some(pts_us);
                }
                if pts_sec <= 2.2 || self.sample_count < 2 {
                    let candidate = hdr_wall_us - pts_us;
                    self.min_origin_us =
                        Some(self.min_origin_us.map_or(candidate, |prev| prev.min(candidate)));
                    self.sample_count += 1;
                }
            }
            return true;
        }
        self.pending_header = None;
        false
    }

    /// Wall-clock offset (microseconds from `spawn`) of the first captured video frame.
    pub fn frame0_offset_us(&self) -> Option<i64> {
        self.min_origin_us
            .map(|origin| origin + self.first_filter_pts_us.unwrap_or(0))
    }
}

pub fn probe_first_video_pts_args(input: &Path) -> Vec<OsString> {
    let mut command = args(["-hide_banner", "-loglevel", "info", "-i"]);
    command.push(input.into());
    command.extend(args([
        "-map", "0:v:0", "-frames:v", "1", "-vf", "showinfo", "-f", "null", "-",
    ]));
    command
}

pub fn parse_showinfo_first_pts_ms(log: &str) -> Option<f64> {
    for line in log.lines() {
        if !line.contains("Parsed_showinfo") {
            continue;
        }
        if let Some(pts_sec) = line
            .split_whitespace()
            .find_map(|tok| tok.strip_prefix("pts_time:"))
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
        {
            return Some(pts_sec * 1000.0);
        }
    }
    None
}

pub fn poster_args(input: &Path, output: &Path) -> Vec<OsString> {
    let mut command = args(["-y", "-hide_banner", "-loglevel", "warning", "-i"]);
    command.push(input.into());
    command.extend(args([
        "-frames:v",
        "1",
        "-update",
        "1",
        "-vf",
        "scale=320:-2:flags=bicubic",
        "-q:v",
        "6",
    ]));
    command.push(output.into());
    command
}

pub fn parse_dshow_devices(log: &str) -> Vec<Device> {
    let mut devices = Vec::new();
    let mut audio_name = None;
    let mut audio_section = false;
    for line in log.lines() {
        let Some((_, message)) = line.split_once("] ") else {
            continue;
        };
        if message.contains("DirectShow audio devices") {
            audio_section = true;
        }
        if message.contains("DirectShow video devices") {
            audio_section = false;
        }
        let quoted = message.split('"').nth(1);
        if message.trim_start().starts_with("Alternative name") {
            if let (Some(name), Some(id)) = (
                audio_name.take(),
                quoted.filter(|id| {
                    id.starts_with("@device_cm_") && !id.chars().any(char::is_control)
                }),
            ) {
                devices.push(Device {
                    id: id.into(),
                    name,
                });
            }
        } else {
            audio_name = quoted
                .filter(|_| {
                    message.contains("(audio)") || (audio_section && !message.contains("(video)"))
                })
                .map(str::to_owned);
        }
    }
    devices
}

pub fn parse_avfoundation_devices(log: &str) -> (Vec<Device>, Vec<Device>) {
    let mut screens = Vec::new();
    let mut microphones = Vec::new();
    let mut audio = false;
    for line in log.lines() {
        let Some((_, message)) = line.split_once("] ") else {
            continue;
        };
        if message.contains("AVFoundation audio devices") {
            audio = true;
        }
        let Some((index, name)) = message
            .trim()
            .strip_prefix('[')
            .and_then(|value| value.split_once("] "))
        else {
            continue;
        };
        if index.parse::<u32>().is_err() {
            continue;
        }
        let device = Device {
            id: index.into(),
            name: name.trim().into(),
        };
        if audio {
            microphones.push(device);
        } else if name.trim().starts_with("Capture screen ") {
            screens.push(device);
        }
    }
    (screens, microphones)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub frames: u64,
    pub elapsed_ms: u64,
    pub bytes: u64,
    pub ended: bool,
}

impl Progress {
    pub fn parse_line(&mut self, line: &str) -> Option<Self> {
        let (key, value) = line.trim().split_once('=')?;
        let number = || value.trim().parse::<u64>().ok();
        match key {
            "frame" => self.frames = number().unwrap_or(self.frames),
            "out_time_us" => {
                self.elapsed_ms = number().map_or(self.elapsed_ms, |value| value / 1000)
            }
            "total_size" => self.bytes = number().unwrap_or(self.bytes),
            "progress" if matches!(value, "continue" | "end") => {
                self.ended = value == "end";
                return Some(*self);
            }
            _ => {}
        }
        None
    }
}
