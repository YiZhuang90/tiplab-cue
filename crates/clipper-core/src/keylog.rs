use crate::atomic_json;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

const TEXT_GAP_MS: u64 = 1200;
const KEY_REPEAT_GAP_MS: u64 = 1000;
const WHEEL_COALESCE_MS: u64 = 600;
const TRANSIENT_CHORD_MS: u64 = 220;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KeyAction {
    #[default]
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KeyEventKind {
    Text,
    Key,
    Shortcut,
    MouseClick,
    MouseWheel,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct KeyEvent {
    pub t_ms: u64,
    pub kind: KeyEventKind,
    pub label: String,
    pub text: Option<String>,
    pub modifiers: Vec<String>,
    #[serde(default)]
    pub action: KeyAction,
    #[serde(default)]
    pub pressed_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_norm: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y_norm: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside_region: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wheel_delta: Option<i16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub before_video_start: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after_video_end: bool,
}

impl Default for KeyEventKind {
    fn default() -> Self {
        Self::Key
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CoordinateSystem {
    pub kind: String,
    pub origin: String,
    pub units: String,
    pub outside_region_allowed: bool,
    pub description: String,
}

impl Default for CoordinateSystem {
    fn default() -> Self {
        Self {
            kind: "relative_to_recording_region".into(),
            origin: "top_left_of_recording_region".into(),
            units: "recording_region_pixels_and_normalized_ratio".into(),
            outside_region_allowed: true,
            description: "All (x, y) coordinates in events and annotations are signed pixels relative to the top-left (0, 0) of the recorded video region (NOT absolute screen coordinates). All normalized ratios (x_norm, y_norm, w_norm, h_norm) divide by the recording region dimensions (video_width, video_height). Negative values or x >= video_width / y >= video_height indicate events outside the recording region (inside_region: false). When a bottom keylog banner is attached (banner_height_px > 0, banner_position: \"bottom\"), encoded_height = video_height + banner_height_px; annotations placed inside the banner band intentionally have y >= video_height and y_norm >= 1.0.".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationTool {
    Laser,
    Rect,
    Arrow,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct AnnotationPoint {
    pub t_ms: u64,
    pub x: i32,
    pub y: i32,
    pub x_norm: f32,
    pub y_norm: f32,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct AnnotationBbox {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub x_norm: f32,
    pub y_norm: f32,
    pub w_norm: f32,
    pub h_norm: f32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Annotation {
    pub id: usize,
    pub tool: AnnotationTool,
    pub color: String,
    pub t_start_ms: u64,
    pub t_end_ms: u64,
    pub points: Vec<AnnotationPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bbox: Option<AnnotationBbox>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub before_video_start: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after_video_end: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct KeystrokeLog {
    pub clip_id: String,
    pub started_at_ms: u64,
    #[serde(default)]
    pub capture_keyboard: bool,
    #[serde(default)]
    pub capture_mouse: bool,
    #[serde(default)]
    pub video_width: u32,
    #[serde(default)]
    pub video_height: u32,
    #[serde(default)]
    pub encoded_width: u32,
    #[serde(default)]
    pub encoded_height: u32,
    #[serde(default)]
    pub banner_height_px: u32,
    #[serde(default)]
    pub banner_position: String,
    #[serde(default)]
    pub coordinate_system: CoordinateSystem,
    pub events: Vec<KeyEvent>,
    pub summary_lines: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
}

/// Normalize a signed pixel coordinate or extent by the recording region dimension.
pub fn normalize_ratio(value: i32, extent: u32) -> f32 {
    if extent == 0 {
        return 0.0;
    }
    (((f64::from(value) / f64::from(extent)) * 10_000.0).round() / 10_000.0) as f32
}

/// Recompute all annotation normalized ratios strictly from integer pixel coordinates
/// relative to `(region_w, region_h)`. Never rescales existing `*_norm` values.
pub fn normalize_annotations_for_region(annotations: &mut [Annotation], region_w: u32, region_h: u32) {
    for ann in annotations {
        for pt in &mut ann.points {
            pt.x_norm = normalize_ratio(pt.x, region_w);
            pt.y_norm = normalize_ratio(pt.y, region_h);
        }
        if let Some(b) = &mut ann.bbox {
            b.x_norm = normalize_ratio(b.x, region_w);
            b.y_norm = normalize_ratio(b.y, region_h);
            b.w_norm = normalize_ratio(b.width, region_w);
            b.h_norm = normalize_ratio(b.height, region_h);
        }
    }
}

/// Backfill encoding/banner geometry metadata on a `KeystrokeLog` (including legacy JSONs)
/// and normalize all stored annotations against the recording region dimensions.
pub fn reconcile_log_geometry(
    log: &mut KeystrokeLog,
    encoded_w: u32,
    encoded_h: u32,
    clip_banner_height_px: u32,
) {
    let banner_h = if clip_banner_height_px > 0 {
        clip_banner_height_px
    } else if log.banner_height_px > 0 {
        log.banner_height_px
    } else if log.video_height > 0 && log.video_height < encoded_h {
        encoded_h - log.video_height
    } else {
        0
    };
    let region_h = if encoded_h > 0 {
        encoded_h.saturating_sub(banner_h)
    } else {
        log.video_height
    };
    let region_w = if encoded_w > 0 {
        encoded_w
    } else {
        log.video_width
    };
    let resolved_encoded_h = if encoded_h > 0 {
        encoded_h
    } else {
        region_h.saturating_add(banner_h)
    };
    log.video_width = region_w;
    log.video_height = region_h;
    log.encoded_width = region_w;
    log.encoded_height = resolved_encoded_h;
    log.banner_height_px = banner_h;
    log.banner_position = if banner_h > 0 {
        "bottom".into()
    } else {
        "none".into()
    };
    log.coordinate_system = CoordinateSystem::default();
    normalize_annotations_for_region(&mut log.annotations, region_w, region_h);
}

/// Shift hook-relative `events` and `annotations` onto video time (`t_video = t_hook - offset_ms`),
/// where `offset_ms = t0 - hook_started`. Clamps pre-start times to `0` (`before_video_start: true`)
/// and flags events beyond `duration_ms` (`after_video_end: true`).
pub fn shift_timeline_ms(
    events: &mut [KeyEvent],
    annotations: &mut [Annotation],
    offset_ms: i64,
    duration_ms: u64,
) {
    for ev in events {
        let shifted = ev.t_ms as i64 - offset_ms;
        if shifted < 0 {
            ev.t_ms = 0;
            ev.before_video_start = true;
        } else {
            ev.t_ms = shifted as u64;
            if ev.t_ms > duration_ms {
                ev.after_video_end = true;
            }
        }
    }
    for ann in annotations {
        let s = ann.t_start_ms as i64 - offset_ms;
        let e = ann.t_end_ms as i64 - offset_ms;
        if s < 0 {
            ann.t_start_ms = 0;
            ann.before_video_start = true;
        } else {
            ann.t_start_ms = s as u64;
        }
        if e < 0 {
            ann.t_end_ms = 0;
            ann.before_video_start = true;
        } else {
            ann.t_end_ms = e as u64;
        }
        if ann.t_start_ms > duration_ms {
            ann.after_video_end = true;
        }
        for pt in &mut ann.points {
            pt.t_ms = (pt.t_ms as i64 - offset_ms).max(0) as u64;
        }
    }
}

/// Convert `hook_started` wall clock (ms) to the wall clock at `t0` (`hook_wall_ms + offset_ms`).
pub fn shift_wall_ms(hook_started_wall_ms: u64, offset_ms: i64) -> u64 {
    (hook_started_wall_ms as i64 + offset_ms).max(0) as u64
}

pub fn summarize_annotations(annotations: &[Annotation]) -> Vec<String> {
    annotations
        .iter()
        .map(|ann| {
            let span = format!(
                "[{}-{}]",
                format_timestamp_ms(ann.t_start_ms),
                format_timestamp_ms(ann.t_end_ms)
            );
            let tool = match ann.tool {
                AnnotationTool::Laser => "laser",
                AnnotationTool::Rect => "box",
                AnnotationTool::Arrow => "arrow",
            };
            let geom = if let Some(b) = &ann.bbox {
                format!("({}, {}) {}×{}", b.x, b.y, b.width, b.height)
            } else if let (Some(first), Some(last)) = (ann.points.first(), ann.points.last()) {
                format!(
                    "({}, {}) -> ({}, {}) [{} pts]",
                    first.x,
                    first.y,
                    last.x,
                    last.y,
                    ann.points.len()
                )
            } else {
                "(empty)".into()
            };
            let note = ann
                .note
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|n| format!(" | {n}"))
                .unwrap_or_default();
            format!("{span} 标注 #{} ({tool}): {geom}{note}", ann.id)
        })
        .collect()
}

pub fn format_timestamp_ms(t_ms: u64) -> String {
    let tenths_total = t_ms / 100;
    let tenths = tenths_total % 10;
    let secs_total = tenths_total / 10;
    let secs = secs_total % 60;
    let mins = secs_total / 60;
    format!("{mins:02}:{secs:02}.{tenths}")
}

fn format_location(ev: &KeyEvent) -> String {
    match (ev.x, ev.y, ev.inside_region) {
        (Some(x), Some(y), Some(false)) => format!("({x}, {y}) [框外]"),
        (Some(x), Some(y), _) => format!("({x}, {y})"),
        (_, _, Some(false)) => "(框外)".into(),
        _ => "(未知坐标)".into(),
    }
}

pub fn summarize_events(events: &[KeyEvent]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut text_start: Option<u64> = None;
    let mut text_last: u64 = 0;
    let mut text_buf = String::new();

    let mut key_start: Option<u64> = None;
    let mut key_last: u64 = 0;
    let mut key_label = String::new();
    let mut key_count: usize = 0;

    let mut wheel_start: Option<u64> = None;
    let mut wheel_last: u64 = 0;
    let mut wheel_label = String::new();
    let mut wheel_loc = String::new();
    let mut wheel_count: usize = 0;

    let flush_text = |lines: &mut Vec<String>, start: &mut Option<u64>, buf: &mut String| {
        if let Some(t) = start.take() {
            let escaped = buf.replace('"', "\\\"");
            lines.push(format!("[{}] 输入: \"{escaped}\"", format_timestamp_ms(t)));
            buf.clear();
        }
    };

    let flush_key = |lines: &mut Vec<String>,
                     start: &mut Option<u64>,
                     label: &mut String,
                     count: &mut usize| {
        if let Some(t) = start.take() {
            if *count > 1 {
                lines.push(format!(
                    "[{}] 按键: {} ×{}",
                    format_timestamp_ms(t),
                    label,
                    *count
                ));
            } else {
                lines.push(format!("[{}] 按键: {}", format_timestamp_ms(t), label));
            }
            label.clear();
            *count = 0;
        }
    };

    let flush_wheel = |lines: &mut Vec<String>,
                       start: &mut Option<u64>,
                       label: &mut String,
                       loc: &mut String,
                       count: &mut usize| {
        if let Some(t) = start.take() {
            if *count > 1 {
                lines.push(format!(
                    "[{}] 滚轮: {} ×{} @ {}",
                    format_timestamp_ms(t),
                    label,
                    *count,
                    loc
                ));
            } else {
                lines.push(format!(
                    "[{}] 滚轮: {} @ {}",
                    format_timestamp_ms(t),
                    label,
                    loc
                ));
            }
            label.clear();
            loc.clear();
            *count = 0;
        }
    };

    for event in events {
        if event.action == KeyAction::Up {
            continue;
        }
        match event.kind {
            KeyEventKind::Text => {
                flush_key(&mut lines, &mut key_start, &mut key_label, &mut key_count);
                flush_wheel(
                    &mut lines,
                    &mut wheel_start,
                    &mut wheel_label,
                    &mut wheel_loc,
                    &mut wheel_count,
                );
                let chunk = event.text.as_deref().unwrap_or(&event.label);
                if text_start.is_some() && event.t_ms.saturating_sub(text_last) > TEXT_GAP_MS {
                    flush_text(&mut lines, &mut text_start, &mut text_buf);
                }
                if text_start.is_none() {
                    text_start = Some(event.t_ms);
                }
                text_last = event.t_ms;
                text_buf.push_str(chunk);
            }
            KeyEventKind::Key => {
                flush_text(&mut lines, &mut text_start, &mut text_buf);
                flush_wheel(
                    &mut lines,
                    &mut wheel_start,
                    &mut wheel_label,
                    &mut wheel_loc,
                    &mut wheel_count,
                );
                if key_start.is_some()
                    && (key_label != event.label
                        || event.t_ms.saturating_sub(key_last) > KEY_REPEAT_GAP_MS)
                {
                    flush_key(&mut lines, &mut key_start, &mut key_label, &mut key_count);
                }
                if key_start.is_none() {
                    key_start = Some(event.t_ms);
                    key_label = event.label.clone();
                    key_count = 1;
                } else {
                    key_count += 1;
                }
                key_last = event.t_ms;
            }
            KeyEventKind::Shortcut => {
                flush_text(&mut lines, &mut text_start, &mut text_buf);
                flush_key(&mut lines, &mut key_start, &mut key_label, &mut key_count);
                flush_wheel(
                    &mut lines,
                    &mut wheel_start,
                    &mut wheel_label,
                    &mut wheel_loc,
                    &mut wheel_count,
                );
                lines.push(format!(
                    "[{}] 组合键: {}",
                    format_timestamp_ms(event.t_ms),
                    event.label
                ));
            }
            KeyEventKind::MouseClick => {
                flush_text(&mut lines, &mut text_start, &mut text_buf);
                flush_key(&mut lines, &mut key_start, &mut key_label, &mut key_count);
                flush_wheel(
                    &mut lines,
                    &mut wheel_start,
                    &mut wheel_label,
                    &mut wheel_loc,
                    &mut wheel_count,
                );
                lines.push(format!(
                    "[{}] 鼠标: {} @ {}",
                    format_timestamp_ms(event.t_ms),
                    event.label,
                    format_location(event)
                ));
            }
            KeyEventKind::MouseWheel => {
                flush_text(&mut lines, &mut text_start, &mut text_buf);
                flush_key(&mut lines, &mut key_start, &mut key_label, &mut key_count);
                if wheel_start.is_some()
                    && (wheel_label != event.label
                        || event.t_ms.saturating_sub(wheel_last) > WHEEL_COALESCE_MS)
                {
                    flush_wheel(
                        &mut lines,
                        &mut wheel_start,
                        &mut wheel_label,
                        &mut wheel_loc,
                        &mut wheel_count,
                    );
                }
                if wheel_start.is_none() {
                    wheel_start = Some(event.t_ms);
                    wheel_label = event.label.clone();
                    wheel_loc = format_location(event);
                    wheel_count = 1;
                } else {
                    wheel_count += 1;
                }
                wheel_last = event.t_ms;
            }
        }
    }

    flush_text(&mut lines, &mut text_start, &mut text_buf);
    flush_key(&mut lines, &mut key_start, &mut key_label, &mut key_count);
    flush_wheel(
        &mut lines,
        &mut wheel_start,
        &mut wheel_label,
        &mut wheel_loc,
        &mut wheel_count,
    );
    lines
}

pub fn format_summary_text(log: &KeystrokeLog) -> String {
    if log.summary_lines.is_empty() {
        summarize_events(&log.events).join("\n")
    } else {
        log.summary_lines.join("\n")
    }
}

pub fn save_keylog(log: &KeystrokeLog, path: &Path) -> io::Result<()> {
    atomic_json(log, path)
}

pub fn load_keylog(path: &Path) -> io::Result<KeystrokeLog> {
    let file = fs::File::open(path)?;
    Ok(serde_json::from_reader(file)?)
}

pub fn load_summary_bounded(path: &Path, max_lines: usize, max_bytes: usize) -> Option<String> {
    let log = load_keylog(path).ok()?;
    let all = if log.summary_lines.is_empty() {
        summarize_events(&log.events)
    } else {
        log.summary_lines
    };
    if all.is_empty() {
        return None;
    }
    let mut out = String::new();
    let total = all.len();
    let mut shown = 0usize;
    for line in all.into_iter().take(max_lines) {
        let extra = if out.is_empty() { 0 } else { 1 } + line.len();
        if out.len() + extra > max_bytes {
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&line);
        shown += 1;
    }
    if shown < total {
        let tail = format!("\n... (共 {total} 条交互记录，已截断显示前 {shown} 条)");
        if out.len() + tail.len() <= max_bytes + 96 {
            out.push_str(&tail);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn ass_time(t_ms: u64) -> String {
    let cs_total = t_ms / 10;
    let cs = cs_total % 100;
    let secs_total = cs_total / 100;
    let secs = secs_total % 60;
    let mins_total = secs_total / 60;
    let mins = mins_total % 60;
    let hours = mins_total / 60;
    format!("{hours}:{mins:02}:{secs:02}.{cs:02}")
}

fn escape_ass_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\r' | '\n' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

fn approx_kbd_width(text: &str) -> i32 {
    text.chars()
        .map(|ch| if ch.is_ascii() { 13 } else { 21 })
        .sum()
}

fn ass_rounded_rect_path(w: i32, h: i32, r: i32) -> String {
    let r = r.min(w / 2).min(h / 2).max(1);
    let c = (r * 55) / 100;
    format!(
        "m {r} 0 l {wr} 0 b {wrc} 0 {w} {rc} {w} {r} l {w} {hr} b {w} {hrc} {wrc} {h} {wr} {h} l {r} {h} b {rc} {h} 0 {hrc} 0 {hr} l 0 {r} b 0 {rc} {rc} 0 {r} 0",
        wr = w - r,
        hr = h - r,
        wrc = w - r + c,
        hrc = h - r + c,
        rc = r - c
    )
}

fn ass_circle_path(d: i32) -> String {
    let r = d / 2;
    let c = (r * 55) / 100;
    format!(
        "m {r} 0 b {rc} 0 {d} {rc2} {d} {r} b {d} {rc} {rc} {d} {r} {d} b {rc2} {d} 0 {rc} 0 {r} b 0 {rc2} {rc2} 0 {r} 0",
        rc = r + c,
        rc2 = r - c
    )
}

#[allow(clippy::too_many_arguments)]
fn append_rounded_box(
    out: &mut String,
    layer: u8,
    start: &str,
    end: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    r: i32,
    fill_bgr: &str,
    border_bgr: &str,
    border_px: &str,
) {
    let shape = ass_rounded_rect_path(w, h, r);
    out.push_str(&format!(
        "Dialogue: {layer},{start},{end},Vector,,0,0,0,,{{\\an7\\pos({x},{y})\\1c{fill_bgr}\\3c{border_bgr}\\bord{border_px}\\shad0\\p1}}{shape}{{\\p0}}\n"
    ));
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct KeyInterval {
    start_ms: u64,
    end_ms: u64,
    keys: Vec<String>,
}

fn merge_adjacent_intervals(intervals: Vec<KeyInterval>) -> Vec<KeyInterval> {
    let mut merged: Vec<KeyInterval> = Vec::with_capacity(intervals.len());
    for item in intervals {
        if item.end_ms <= item.start_ms {
            continue;
        }
        if let Some(last) = merged.last_mut() {
            if last.keys == item.keys && last.end_ms == item.start_ms {
                last.end_ms = item.end_ms;
                continue;
            }
        }
        merged.push(item);
    }
    merged
}

fn is_strict_subset(sub: &[String], sup: &[String]) -> bool {
    sub.len() < sup.len() && sub.iter().all(|k| sup.contains(k))
}

fn is_wheel_label(label: &str) -> bool {
    matches!(label, "Wheel ↑" | "Wheel ↓")
}

fn build_state_tracked_intervals(
    events: &[KeyEvent],
    total_ms: u64,
    min_flash_ms: u64,
) -> Vec<KeyInterval> {
    let mut raw: Vec<KeyInterval> = Vec::new();
    let mut cur_t = 0u64;
    let mut cur_keys: Vec<String> = Vec::new();
    let mut pending_wheel_until: Option<u64> = None;
    let mut held_after_wheel: Vec<String> = Vec::new();

    for ev in events {
        let t = ev.t_ms.min(total_ms);
        if let Some(w_end) = pending_wheel_until {
            if t > w_end {
                if w_end > cur_t {
                    raw.push(KeyInterval {
                        start_ms: cur_t,
                        end_ms: w_end,
                        keys: cur_keys.clone(),
                    });
                }
                cur_t = w_end;
                cur_keys = std::mem::take(&mut held_after_wheel);
            }
        }
        if ev.pressed_keys != cur_keys {
            if t > cur_t {
                raw.push(KeyInterval {
                    start_ms: cur_t,
                    end_ms: t,
                    keys: cur_keys.clone(),
                });
                cur_t = t;
            }
            cur_keys = ev.pressed_keys.clone();
        } else if ev.kind == KeyEventKind::MouseWheel {
            // Same wheel state re-triggered: refresh hold timer cleanly
            cur_keys = ev.pressed_keys.clone();
        }
        if ev.kind == KeyEventKind::MouseWheel {
            pending_wheel_until = Some(t.saturating_add(min_flash_ms).min(total_ms));
            held_after_wheel = ev
                .pressed_keys
                .iter()
                .filter(|k| !is_wheel_label(k))
                .cloned()
                .collect();
        } else {
            pending_wheel_until = None;
            held_after_wheel.clear();
        }
    }
    if let Some(w_end) = pending_wheel_until {
        if w_end > cur_t {
            raw.push(KeyInterval {
                start_ms: cur_t,
                end_ms: w_end,
                keys: cur_keys,
            });
            cur_t = w_end;
            cur_keys = held_after_wheel;
        }
    }
    if total_ms > cur_t {
        raw.push(KeyInterval {
            start_ms: cur_t,
            end_ms: total_ms,
            keys: cur_keys,
        });
    }
    let mut intervals = merge_adjacent_intervals(raw);

    // Absorb transient chord lift-off flickers (< 220ms strict non-empty subsets before shrinking further/empty)
    loop {
        let mut changed = false;
        let mut i = 0;
        while i + 1 < intervals.len() {
            let cur = &intervals[i];
            let next = &intervals[i + 1];
            let next_dur = next.end_ms.saturating_sub(next.start_ms);
            let shrinks_after = intervals
                .get(i + 2)
                .is_none_or(|after| is_strict_subset(&after.keys, &next.keys));
            if !cur.keys.is_empty()
                && !next.keys.is_empty()
                && is_strict_subset(&next.keys, &cur.keys)
                && next_dur < TRANSIENT_CHORD_MS
                && shrinks_after
            {
                intervals[i].end_ms = next.end_ms;
                intervals.remove(i + 1);
                changed = true;
                continue;
            }
            i += 1;
        }
        intervals = merge_adjacent_intervals(intervals);
        if !changed {
            break;
        }
    }

    // Apply minimum frame visibility floor when returning to idle so fast taps remain visible
    for i in 0..intervals.len() {
        if intervals[i].keys.is_empty() {
            continue;
        }
        let dur = intervals[i].end_ms.saturating_sub(intervals[i].start_ms);
        if dur < min_flash_ms {
            if let Some(next_empty_end) = intervals
                .get(i + 1)
                .filter(|next| next.keys.is_empty())
                .map(|next| next.end_ms)
            {
                let target_end = intervals[i].start_ms.saturating_add(min_flash_ms).min(next_empty_end);
                intervals[i].end_ms = target_end;
                intervals[i + 1].start_ms = target_end;
            }
        }
    }

    merge_adjacent_intervals(intervals)
}

fn legacy_event_keys(ev: &KeyEvent) -> Vec<String> {
    let parts: Vec<String> = ev
        .label
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.len() == 1 && s.is_ascii() {
                s.to_ascii_uppercase()
            } else {
                s.to_string()
            }
        })
        .collect();
    if parts.is_empty() && !ev.label.is_empty() {
        vec![ev.label.clone()]
    } else {
        parts
    }
}

fn build_legacy_intervals(
    events: &[KeyEvent],
    total_ms: u64,
    min_flash_ms: u64,
) -> Vec<KeyInterval> {
    let mut intervals: Vec<KeyInterval> = Vec::new();
    let mut cursor = 0u64;

    for (idx, ev) in events.iter().enumerate() {
        let keys = legacy_event_keys(ev);
        if keys.is_empty() {
            continue;
        }
        let start = ev.t_ms.min(total_ms.saturating_sub(50)).max(cursor);
        let next_t = events
            .get(idx + 1)
            .map_or(total_ms, |next| next.t_ms.min(total_ms));
        let end = start.saturating_add(min_flash_ms).min(next_t).min(total_ms);
        if start > cursor {
            intervals.push(KeyInterval {
                start_ms: cursor,
                end_ms: start,
                keys: Vec::new(),
            });
        }
        if end > start {
            intervals.push(KeyInterval {
                start_ms: start,
                end_ms: end,
                keys,
            });
            cursor = end;
        }
    }
    if cursor < total_ms {
        intervals.push(KeyInterval {
            start_ms: cursor,
            end_ms: total_ms,
            keys: Vec::new(),
        });
    }
    if intervals.is_empty() {
        intervals.push(KeyInterval {
            start_ms: 0,
            end_ms: total_ms,
            keys: Vec::new(),
        });
    }
    intervals
}

enum KeycapVariant {
    Modifier,
    MouseAccent,
    MouseWarn,
    Normal,
}

fn keycap_variant(label: &str) -> KeycapVariant {
    match label {
        "Ctrl" | "Shift" | "Alt" | "Win" => KeycapVariant::Modifier,
        "LMB" | "MMB" | "Wheel ↑" | "Wheel ↓" => KeycapVariant::MouseAccent,
        "RMB" => KeycapVariant::MouseWarn,
        _ => KeycapVariant::Normal,
    }
}

fn keycap_colors(variant: KeycapVariant) -> (&'static str, &'static str, &'static str) {
    match variant {
        KeycapVariant::Modifier => ("&H463F3F&", "&H2A2727&", "&HAAA1A1&"),
        KeycapVariant::MouseAccent => ("&H2B3B30&", "&H1D2620&", "&H80DE4A&"),
        KeycapVariant::MouseWarn => ("&H2E3845&", "&H1D252E&", "&H24BFFB&"),
        KeycapVariant::Normal => ("&H2A2727&", "&H1B1818&", "&H5B5252&"),
    }
}

fn click_ripple_color(label: &str) -> &'static str {
    if label.contains("RMB") {
        "&H24BFFB&"
    } else if label.contains("MMB") {
        "&HF8BD38&"
    } else {
        "&H80DE4A&"
    }
}

pub fn generate_banner_ass(
    events: &[KeyEvent],
    video_width: u32,
    video_height: u32,
    duration_ms: u64,
    fps: u8,
) -> String {
    let total_ms = duration_ms.max(600);
    let banner_h = crate::ffmpeg::KEYLOG_BANNER_HEIGHT as i32;
    let play_w = video_width.max(320) as i32;
    let banner_top = video_height as i32;
    let play_h = banner_top + banner_h;
    let cy = banner_top + banner_h / 2;

    let frame_ms = 1000u64 / u64::from(fps.max(1));
    let min_flash_ms = (frame_ms + 80).max(350);

    let mut out = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {play_w}\nPlayResY: {play_h}\nWrapStyle: 2\nScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: UI,Microsoft YaHei UI,15,&H00A1A1AA,&H000000FF,&H0009090B,&H00000000,0,0,0,0,100,100,0,0,1,0,0,4,0,0,0,1\n\
         Style: Kbd,Consolas,22,&H00FAFAFA,&H000000FF,&H001B1818,&H00000000,-1,0,0,0,100,100,0,0,1,0,0,5,0,0,0,1\n\
         Style: Vector,Arial,12,&H001B1818,&H000000FF,&H00463F3F,&H00000000,0,0,0,0,100,100,0,0,1,1,0,7,0,0,0,1\n\n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    );

    // Render video-area click ripples for in-region mouse clicks
    let dot_shape = ass_circle_path(8);
    let ring1_shape = ass_circle_path(28);
    let ring2_shape = ass_circle_path(48);
    let ring3_shape = ass_circle_path(66);
    for ev in events {
        if ev.kind != KeyEventKind::MouseClick
            || ev.action != KeyAction::Down
            || ev.inside_region != Some(true)
        {
            continue;
        }
        let (Some(vx), Some(vy)) = (ev.x, ev.y) else {
            continue;
        };
        if vx < 0 || vx >= play_w || vy < 0 || vy >= banner_top {
            continue;
        }
        let color = click_ripple_color(&ev.label);
        let t0 = ev.t_ms.min(total_ms);
        let t1 = t0.saturating_add(180).min(total_ms);
        let t2 = t0.saturating_add(380).min(total_ms);
        let t3 = t0.saturating_add(560).min(total_ms);
        if t1 > t0 {
            let s = ass_time(t0);
            let e = ass_time(t1);
            out.push_str(&format!(
                "Dialogue: 3,{s},{e},Vector,,0,0,0,,{{\\an7\\clip(0,0,{play_w},{banner_top})\\pos({dx},{dy})\\1c{color}\\1a&H40&\\bord0\\shad0\\p1}}{dot_shape}{{\\p0}}\n",
                dx = vx - 4,
                dy = vy - 4
            ));
            out.push_str(&format!(
                "Dialogue: 3,{s},{e},Vector,,0,0,0,,{{\\an7\\clip(0,0,{play_w},{banner_top})\\pos({rx},{ry})\\1a&HFF&\\3c{color}\\3a&H10&\\bord3\\shad0\\p1}}{ring1_shape}{{\\p0}}\n",
                rx = vx - 14,
                ry = vy - 14
            ));
        }
        if t2 > t1 {
            let s = ass_time(t1);
            let e = ass_time(t2);
            out.push_str(&format!(
                "Dialogue: 3,{s},{e},Vector,,0,0,0,,{{\\an7\\clip(0,0,{play_w},{banner_top})\\pos({rx},{ry})\\1a&HFF&\\3c{color}\\3a&H50&\\bord2.5\\shad0\\p1}}{ring2_shape}{{\\p0}}\n",
                rx = vx - 24,
                ry = vy - 24
            ));
        }
        if t3 > t2 {
            let s = ass_time(t2);
            let e = ass_time(t3);
            out.push_str(&format!(
                "Dialogue: 3,{s},{e},Vector,,0,0,0,,{{\\an7\\clip(0,0,{play_w},{banner_top})\\pos({rx},{ry})\\1a&HFF&\\3c{color}\\3a&H98&\\bord2\\shad0\\p1}}{ring3_shape}{{\\p0}}\n",
                rx = vx - 33,
                ry = vy - 33
            ));
        }
    }

    let intervals = if events.is_empty() {
        vec![KeyInterval {
            start_ms: 0,
            end_ms: total_ms,
            keys: Vec::new(),
        }]
    } else if events
        .iter()
        .any(|ev| !ev.pressed_keys.is_empty() || ev.action == KeyAction::Up)
    {
        build_state_tracked_intervals(events, total_ms, min_flash_ms)
    } else {
        build_legacy_intervals(events, total_ms, min_flash_ms)
    };

    let content_left = 16;
    let content_right = (play_w - 16).max(64);
    let avail_w = content_right - content_left;

    let cap_h = 44;
    let cap_y = banner_top + 16;
    let cap_r = 8;
    let plus_w = 24;

    for interval in intervals {
        if interval.end_ms <= interval.start_ms || interval.keys.is_empty() {
            continue;
        }
        let start = ass_time(interval.start_ms);
        let end = ass_time(interval.end_ms);

        let raw_widths: Vec<i32> = interval
            .keys
            .iter()
            .map(|k| (approx_kbd_width(k) + 28).max(48))
            .collect();

        let mut fit_count = 0usize;
        let mut group_w = 0i32;
        for (idx, w) in raw_widths.iter().enumerate() {
            let needed = if idx == 0 { *w } else { plus_w + *w };
            if idx == 0 || group_w + needed <= avail_w {
                group_w += needed;
                fit_count += 1;
            } else {
                break;
            }
        }
        if fit_count == 0 {
            continue;
        }

        let clamped_group_w = group_w.min(avail_w);
        let mut x = if group_w < avail_w {
            content_left + (avail_w - clamped_group_w) / 2
        } else {
            content_left
        };

        for idx in 0..fit_count {
            if idx > 0 {
                let plus_cx = x + plus_w / 2;
                out.push_str(&format!(
                    "Dialogue: 2,{start},{end},UI,,0,0,0,,{{\\an5\\pos({plus_cx},{cy})\\fs18\\c&H7A7171&}}+\n"
                ));
                x += plus_w;
            }
            let key = &interval.keys[idx];
            let cap_w = raw_widths[idx].min(avail_w);
            let (lip_fill, body_fill, body_border) = keycap_colors(keycap_variant(key));

            // Layer 0: tactile 3px bottom lip
            append_rounded_box(
                &mut out,
                0,
                &start,
                &end,
                x,
                cap_y + 3,
                cap_w,
                cap_h,
                cap_r,
                lip_fill,
                lip_fill,
                "0",
            );
            // Layer 1: keycap body
            append_rounded_box(
                &mut out,
                1,
                &start,
                &end,
                x,
                cap_y,
                cap_w,
                cap_h,
                cap_r,
                body_fill,
                body_border,
                "1.5",
            );
            // Layer 2: keycap label
            let cap_cx = x + cap_w / 2;
            let escaped = escape_ass_text(key);
            out.push_str(&format!(
                "Dialogue: 2,{start},{end},Kbd,,0,0,0,,{{\\an5\\pos({cap_cx},{cy})\\c&HFAFAFA&}}{escaped}\n"
            ));
            x += cap_w;
        }
    }

    out
}

fn ass_color_from_hex(hex: &str) -> &'static str {
    match hex.trim().to_ascii_lowercase().as_str() {
        "#ef4444" => "&H4444EF&",
        "#f59e0b" => "&H0B9EF5&",
        "#22c55e" => "&H5EC522&",
        "#38bdf8" => "&HF8BD38&",
        _ => "&H4444EF&",
    }
}

fn ass_line_quad_path(x1: f64, y1: f64, x2: f64, y2: f64, width: f64) -> Option<String> {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len = dx.hypot(dy);
    if len < 0.5 {
        return None;
    }
    let hw = width * 0.5;
    let nx = -dy / len * hw;
    let ny = dx / len * hw;
    Some(format!(
        "m {} {} l {} {} l {} {} l {} {}",
        (x1 + nx).round() as i32,
        (y1 + ny).round() as i32,
        (x2 + nx).round() as i32,
        (y2 + ny).round() as i32,
        (x2 - nx).round() as i32,
        (y2 - ny).round() as i32,
        (x1 - nx).round() as i32,
        (y1 - ny).round() as i32
    ))
}

fn append_vector_poly(
    out: &mut String,
    layer: u8,
    start: &str,
    end: &str,
    clip_w: i32,
    clip_h: i32,
    fill_bgr: &str,
    alpha_hex: &str,
    border_opt: &str,
    path: &str,
) {
    out.push_str(&format!(
        "Dialogue: {layer},{start},{end},Vector,,0,0,0,,{{\\an7\\clip(0,0,{clip_w},{clip_h})\\pos(0,0)\\1c{fill_bgr}\\1a{alpha_hex}{border_opt}\\shad0\\p1}}{path}{{\\p0}}\n"
    ));
}

fn append_id_badge(
    out: &mut String,
    start: &str,
    end: &str,
    id: usize,
    x: i32,
    y: i32,
    fill_bgr: &str,
    clip_w: i32,
    clip_h: i32,
) {
    let bx = x.clamp(2, (clip_w - 28).max(2));
    let by = y.clamp(2, (clip_h - 20).max(2));
    let badge_w = if id >= 10 { 30 } else { 24 };
    let badge_h = 18;
    append_rounded_box(
        out,
        6,
        start,
        end,
        bx,
        by,
        badge_w,
        badge_h,
        4,
        fill_bgr,
        "&H0B0909&",
        "1",
    );
    let cx = bx + badge_w / 2;
    let cy = by + badge_h / 2;
    out.push_str(&format!(
        "Dialogue: 7,{start},{end},UI,,0,0,0,,{{\\an5\\pos({cx},{cy})\\fs12\\b1\\c&HFAFAFA&}}#{id}\n"
    ));
}

pub fn generate_annotations_ass(
    annotations: &[Annotation],
    video_width: u32,
    video_height: u32,
    duration_ms: u64,
) -> String {
    let total_ms = duration_ms.max(600);
    let play_w = video_width.max(320) as i32;
    let play_h = video_height.max(64) as i32;

    let mut out = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {play_w}\nPlayResY: {play_h}\nWrapStyle: 2\nScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: UI,Microsoft YaHei UI,13,&H00FAFAFA,&H000000FF,&H0009090B,&H00000000,0,0,0,0,100,100,0,0,1,0,0,5,0,0,0,1\n\
         Style: Vector,Arial,12,&H004444EF,&H000000FF,&H0009090B,&H00000000,0,0,0,0,100,100,0,0,1,0,0,7,0,0,0,1\n\n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    );

    let cap_glow_9 = ass_circle_path(9);
    let cap_core_4 = ass_circle_path(4);

    for ann in annotations {
        let color = ass_color_from_hex(&ann.color);
        match ann.tool {
            AnnotationTool::Laser => {
                if ann.points.is_empty() {
                    continue;
                }
                let stages = [
                    (0u64, 450u64, "&H90&", "&H10&", 9.0, 3.5),
                    (450, 900, "&HB8&", "&H60&", 8.0, 3.0),
                    (900, 1250, "&HD8&", "&HA8&", 5.5, 2.0),
                ];
                if ann.points.len() == 1 {
                    let p = &ann.points[0];
                    let seg_t = p.t_ms.max(ann.t_start_ms).min(total_ms);
                    for (d0, d1, ga, ca, _, _) in stages {
                        let s_ms = seg_t.saturating_add(d0).min(total_ms);
                        let e_ms = seg_t.saturating_add(d1).min(total_ms);
                        if e_ms <= s_ms {
                            continue;
                        }
                        let s = ass_time(s_ms);
                        let e = ass_time(e_ms);
                        out.push_str(&format!(
                            "Dialogue: 4,{s},{e},Vector,,0,0,0,,{{\\an7\\clip(0,0,{play_w},{play_h})\\pos({gx},{gy})\\1c{color}\\1a{ga}\\bord0\\shad0\\p1}}{cap_glow_9}{{\\p0}}\n",
                            gx = p.x - 4,
                            gy = p.y - 4
                        ));
                        out.push_str(&format!(
                            "Dialogue: 5,{s},{e},Vector,,0,0,0,,{{\\an7\\clip(0,0,{play_w},{play_h})\\pos({cx},{cy})\\1c&HFAFAFA&\\1a{ca}\\bord0\\shad0\\p1}}{cap_core_4}{{\\p0}}\n",
                            cx = p.x - 2,
                            cy = p.y - 2
                        ));
                    }
                    continue;
                }
                for pair in ann.points.windows(2) {
                    let (p1, p2) = (&pair[0], &pair[1]);
                    let seg_t = p1.t_ms.max(ann.t_start_ms).min(total_ms);
                    for (d0, d1, ga, ca, gw, cw) in stages {
                        let s_ms = seg_t.saturating_add(d0).min(total_ms);
                        let e_ms = seg_t.saturating_add(d1).min(total_ms);
                        if e_ms <= s_ms {
                            continue;
                        }
                        let s = ass_time(s_ms);
                        let e = ass_time(e_ms);
                        if let Some(q_glow) =
                            ass_line_quad_path(f64::from(p1.x), f64::from(p1.y), f64::from(p2.x), f64::from(p2.y), gw)
                        {
                            append_vector_poly(
                                &mut out,
                                4,
                                &s,
                                &e,
                                play_w,
                                play_h,
                                color,
                                ga,
                                "\\bord0",
                                &q_glow,
                            );
                        }
                        if let Some(q_core) =
                            ass_line_quad_path(f64::from(p1.x), f64::from(p1.y), f64::from(p2.x), f64::from(p2.y), cw)
                        {
                            append_vector_poly(
                                &mut out,
                                5,
                                &s,
                                &e,
                                play_w,
                                play_h,
                                "&HFAFAFA&",
                                ca,
                                "\\bord0",
                                &q_core,
                            );
                        }
                        out.push_str(&format!(
                            "Dialogue: 4,{s},{e},Vector,,0,0,0,,{{\\an7\\clip(0,0,{play_w},{play_h})\\pos({gx},{gy})\\1c{color}\\1a{ga}\\bord0\\shad0\\p1}}{cap_glow_9}{{\\p0}}\n",
                            gx = p1.x - 4,
                            gy = p1.y - 4
                        ));
                    }
                }
            }
            AnnotationTool::Rect => {
                let (bx, by, bw, bh) = if let Some(b) = &ann.bbox {
                    (b.x, b.y, b.width.max(12), b.height.max(12))
                } else if let (Some(p0), Some(p1)) = (ann.points.first(), ann.points.last()) {
                    let x = p0.x.min(p1.x);
                    let y = p0.y.min(p1.y);
                    (x, y, (p1.x - p0.x).abs().max(12), (p1.y - p0.y).abs().max(12))
                } else {
                    continue;
                };
                let t0 = ann.t_start_ms.min(total_ms);
                let t1 = ann.t_end_ms.max(t0.saturating_add(100)).min(total_ms);
                if t1 <= t0 {
                    continue;
                }
                let s = ass_time(t0);
                let e = ass_time(t1);
                let shape = ass_rounded_rect_path(bw, bh, 6);
                out.push_str(&format!(
                    "Dialogue: 4,{s},{e},Vector,,0,0,0,,{{\\an7\\clip(0,0,{play_w},{play_h})\\pos({bx},{by})\\1a&HFF&\\3c{color}\\bord3\\shad0\\p1}}{shape}{{\\p0}}\n"
                ));
                append_id_badge(&mut out, &s, &e, ann.id, bx, by - 20, color, play_w, play_h);
            }
            AnnotationTool::Arrow => {
                let (Some(p0), Some(p1)) = (ann.points.first(), ann.points.last()) else {
                    continue;
                };
                let dx = f64::from(p1.x - p0.x);
                let dy = f64::from(p1.y - p0.y);
                let len = dx.hypot(dy);
                if len < 4.0 {
                    continue;
                }
                let t0 = ann.t_start_ms.min(total_ms);
                let t1 = ann.t_end_ms.max(t0.saturating_add(100)).min(total_ms);
                if t1 <= t0 {
                    continue;
                }
                let s = ass_time(t0);
                let e = ass_time(t1);
                let ux = dx / len;
                let uy = dy / len;
                let px = -uy;
                let py = ux;
                let head_len = (len * 0.28).clamp(14.0, 24.0);
                let head_half = 8.5;
                let sx2 = f64::from(p1.x) - ux * head_len * 0.7;
                let sy2 = f64::from(p1.y) - uy * head_len * 0.7;
                if let Some(shaft) = ass_line_quad_path(f64::from(p0.x), f64::from(p0.y), sx2, sy2, 4.0) {
                    append_vector_poly(
                        &mut out,
                        4,
                        &s,
                        &e,
                        play_w,
                        play_h,
                        color,
                        "&H00&",
                        "\\bord1\\3c&H09090B&",
                        &shaft,
                    );
                }
                let bx_c = f64::from(p1.x) - ux * head_len;
                let by_c = f64::from(p1.y) - uy * head_len;
                let head_path = format!(
                    "m {} {} l {} {} l {} {}",
                    p1.x,
                    p1.y,
                    (bx_c + px * head_half).round() as i32,
                    (by_c + py * head_half).round() as i32,
                    (bx_c - px * head_half).round() as i32,
                    (by_c - py * head_half).round() as i32,
                );
                append_vector_poly(
                    &mut out,
                    5,
                    &s,
                    &e,
                    play_w,
                    play_h,
                    color,
                    "&H00&",
                    "\\bord1\\3c&H09090B&",
                    &head_path,
                );
                append_id_badge(
                    &mut out,
                    &s,
                    &e,
                    ann.id,
                    p0.x - 10,
                    p0.y - 22,
                    color,
                    play_w,
                    play_h,
                );
            }
        }
    }

    out
}
