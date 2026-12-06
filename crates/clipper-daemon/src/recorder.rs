use crate::native;
use clipper_core::{
    config::Settings,
    ffmpeg::{self, Capture, Progress},
    geometry::{scaled_size, Monitor, PhysicalRect},
    keylog::{
        generate_annotations_ass, generate_banner_ass, normalize_annotations_for_region,
        save_keylog, shift_timeline_ms, shift_wall_ms, summarize_annotations, summarize_events,
        CoordinateSystem, KeyAction, KeyEventKind, KeystrokeLog,
    },
    now_ms,
    ring::{Clip, Ring, LEASE_MS},
};
use std::{
    collections::VecDeque,
    ffi::OsString,
    fs,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

pub const STOP: u8 = 1;
pub const CANCEL: u8 = 2;

pub struct Job {
    pub exe: PathBuf,
    pub capture: Capture,
    pub monitor: Monitor,
    pub rect: PhysicalRect,
    pub settings: Settings,
    pub microphone: Option<String>,
    pub ring: Ring,
    pub signal: Arc<AtomicU8>,
}

struct Attempt {
    progress: Progress,
    success: bool,
    details: String,
    spawned_at: Instant,
    frame0_offset_us: Option<i64>,
}

impl Job {
    pub fn run(
        &self,
        publish_progress: impl Fn(Progress) + Send + Sync + 'static,
        publish_audio: impl Fn(u8) + Send + Sync + 'static,
        publish_keys: impl Fn(Vec<String>) + Send + Sync + 'static,
        publish_laser: impl Fn(bool) + Send + Sync + 'static,
    ) -> io::Result<Option<Clip>> {
        let progress = Arc::new(publish_progress);
        let audio = Arc::new(publish_audio);
        let keys_cb = Arc::new(publish_keys);
        let laser_cb = Arc::new(publish_laser);
        let id = Ring::new_id();
        let mkv = self.ring.path(&id, "part.mkv");
        let mp4 = self.ring.path(&id, "part.mp4");
        let poster = self.ring.path(&id, "jpg");
        let events_file = self.ring.path(&id, "events.json");
        let ass = self.ring.path(&id, "keys.ass");
        let result = self.finish(
            &id,
            &mkv,
            &mp4,
            &poster,
            &events_file,
            &ass,
            progress,
            audio,
            keys_cb,
            laser_cb,
        );
        let _ = fs::remove_file(&mkv);
        let _ = fs::remove_file(&ass);
        if !matches!(result, Ok(Some(_))) {
            let _ = fs::remove_file(&mp4);
            let _ = fs::remove_file(&poster);
            let _ = fs::remove_file(&events_file);
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn finish<
        P: Fn(Progress) + Send + Sync + 'static,
        A: Fn(u8) + Send + Sync + 'static,
        K: Fn(Vec<String>) + Send + Sync + 'static,
        L: Fn(bool) + Send + Sync + 'static,
    >(
        &self,
        id: &str,
        mkv: &Path,
        mp4: &Path,
        poster: &Path,
        events_file: &Path,
        ass: &Path,
        progress: Arc<P>,
        audio: Arc<A>,
        keys_cb: Arc<K>,
        laser_cb: Arc<L>,
    ) -> io::Result<Option<Clip>> {
        if self.signal.load(Ordering::Acquire) != 0 {
            return Ok(None);
        }
        let started_at_ms = now_ms();
        let encoding = self.settings.encoding();
        let (width, height) = scaled_size(
            self.rect.width,
            self.rect.height,
            encoding.max_edge,
            encoding.scale_percent,
        );
        let capture_kb = self.settings.keylog_enabled;
        let capture_mouse = self.settings.mouselog_enabled;
        let capture_any = capture_kb || capture_mouse;
        let live_laser = cfg!(windows);
        let key_recorder = if capture_any || live_laser {
            let publisher = Arc::clone(&keys_cb);
            let laser_pub = Arc::clone(&laser_cb);
            let config = native::InputCaptureConfig {
                capture_keyboard: capture_kb,
                capture_mouse,
                live_laser,
                ignore_hotkey: self.settings.hotkey.clone(),
                rect: self.rect,
                video_width: width,
                video_height: height,
                scale_factor: self.monitor.scale_factor,
            };
            match native::KeystrokeRecorder::start(
                config,
                move |keys| publisher(keys),
                move |active| laser_pub(active),
            ) {
                Ok(rec) => Some(rec),
                Err(error) => {
                    eprintln!("input hook failed: {error}");
                    None
                }
            }
        } else {
            None
        };
        let mut attempt = self.record(&self.capture, mkv, Arc::clone(&progress), Arc::clone(&audio))?;
        if matches!(self.capture, Capture::Dda { .. })
            && attempt.progress.frames == 0
            && !attempt.success
            && self.signal.load(Ordering::Acquire) == 0
        {
            eprintln!("ddagrab initialization failed: {}", attempt.details);
            let _ = fs::remove_file(mkv);
            attempt = self.record(&Capture::Gdi, mkv, progress, audio)?;
        }
        let native::CaptureResult {
            mut events,
            mut annotations,
            hook_started,
            hook_started_wall_ms,
        } = key_recorder.map_or_else(
            native::CaptureResult::default,
            native::KeystrokeRecorder::finish,
        );
        let signal = self.signal.load(Ordering::Acquire);
        if signal == CANCEL {
            return Ok(None);
        }
        if attempt.progress.frames == 0 {
            return if signal == STOP || attempt.success {
                Ok(None)
            } else {
                Err(io::Error::other(format!(
                    "FFmpeg recording failed: {}",
                    attempt.details
                )))
            };
        }
        let duration_ms = attempt
            .progress
            .elapsed_ms
            .max(attempt.progress.frames.saturating_mul(1000) / u64::from(encoding.fps));
        let mkv_first_pts_ms = self.probe_mkv_first_pts_ms(mkv).unwrap_or(0.0);
        let started_at_ms = if let Some(hs) = hook_started {
            let spawn_minus_hook_us: i64 = if attempt.spawned_at >= hs {
                attempt.spawned_at.duration_since(hs).as_micros() as i64
            } else {
                -(hs.duration_since(attempt.spawned_at).as_micros() as i64)
            };
            let frame0_us = attempt.frame0_offset_us.unwrap_or(0);
            let mkv_first_pts_us = (mkv_first_pts_ms * 1000.0).round() as i64;
            let offset_ms = ((spawn_minus_hook_us + frame0_us - mkv_first_pts_us) as f64 / 1000.0)
                .round() as i64;
            shift_timeline_ms(&mut events, &mut annotations, offset_ms, duration_ms);
            shift_wall_ms(hook_started_wall_ms.unwrap_or(started_at_ms), offset_ms)
        } else {
            started_at_ms
        };
        let banner_height_px = if capture_any {
            ffmpeg::KEYLOG_BANNER_HEIGHT
        } else {
            0
        };
        let final_height = height + banner_height_px;
        for (idx, ann) in annotations.iter_mut().enumerate() {
            ann.id = idx + 1;
        }
        normalize_annotations_for_region(&mut annotations, width, height);
        let laser_ass = self.ring.path(id, "laser.ass");
        let banner_opt = if capture_any {
            let script = generate_banner_ass(&events, width, height, duration_ms, encoding.fps);
            fs::write(ass, script)?;
            Some(ass)
        } else {
            None
        };
        let ann_opt = if !annotations.is_empty() {
            let script = generate_annotations_ass(&annotations, width, final_height, duration_ms);
            fs::write(&laser_ass, script)?;
            Some(laser_ass.as_path())
        } else {
            None
        };
        let final_fps = if ann_opt.is_some() {
            encoding.fps.max(10)
        } else {
            encoding.fps
        };
        let encode_result = if banner_opt.is_some() || ann_opt.is_some() {
            self.run_stage(ffmpeg::render_recording_overlays_args(
                mkv,
                banner_opt,
                ann_opt,
                encoding.crf,
                ann_opt.map(|_| final_fps),
                mp4,
            ))
        } else {
            self.run_stage(ffmpeg::remux_args(mkv, mp4))
        };
        let _ = fs::remove_file(&laser_ass);
        encode_result?;
        self.run_stage(ffmpeg::poster_args(mp4, poster))?;
        if self.signal.load(Ordering::Acquire) == CANCEL {
            return Ok(None);
        }
        let keystroke_count = events
            .iter()
            .filter(|e| {
                e.action == KeyAction::Down
                    && matches!(
                        e.kind,
                        KeyEventKind::Key | KeyEventKind::Shortcut | KeyEventKind::Text
                    )
            })
            .count();
        let mouse_event_count = events
            .iter()
            .filter(|e| {
                e.action == KeyAction::Down
                    && matches!(e.kind, KeyEventKind::MouseClick | KeyEventKind::MouseWheel)
            })
            .count();
        let has_keystrokes = capture_kb && keystroke_count > 0;
        let has_mouse_events = capture_mouse && mouse_event_count > 0;
        if capture_any || !annotations.is_empty() {
            let mut summary_lines = if capture_any {
                summarize_events(&events)
            } else {
                Vec::new()
            };
            summary_lines.extend(summarize_annotations(&annotations));
            let log = KeystrokeLog {
                clip_id: id.into(),
                started_at_ms,
                capture_keyboard: capture_kb,
                capture_mouse,
                video_width: width,
                video_height: height,
                encoded_width: width,
                encoded_height: final_height,
                banner_height_px,
                banner_position: if banner_height_px > 0 {
                    "bottom".into()
                } else {
                    "none".into()
                },
                coordinate_system: CoordinateSystem::default(),
                events,
                summary_lines,
                annotations: annotations.clone(),
            };
            if let Err(error) = save_keylog(&log, events_file) {
                eprintln!("save events.json failed: {error}");
            }
        }
        let now = now_ms();
        let size_bytes = fs::metadata(mp4)?.len();
        Ok(Some(Clip {
            clip_id: id.into(),
            mp4_path: self.ring.path(id, "mp4"),
            poster_path: poster.into(),
            created_at_ms: now,
            last_accessed_at_ms: now,
            expires_at_ms: now.saturating_add(LEASE_MS),
            duration_ms,
            width,
            height: final_height,
            fps: final_fps,
            size_bytes,
            has_audio: self.microphone.is_some(),
            has_keystrokes,
            keystroke_count,
            has_mouse_events,
            mouse_event_count,
            annotation_count: annotations.len(),
            banner_height_px,
            saved_path: None,
            clipboard_seq: None,
        }))
    }

    fn probe_mkv_first_pts_ms(&self, mkv: &Path) -> Option<f64> {
        let output = ffmpeg::command(&self.exe)
            .args(ffmpeg::probe_first_video_pts_args(mkv))
            .stdin(Stdio::null())
            .output()
            .ok()?;
        ffmpeg::parse_showinfo_first_pts_ms(&String::from_utf8_lossy(&output.stderr))
    }

    fn run_stage(&self, args: Vec<OsString>) -> io::Result<()> {
        let output = ffmpeg::command(&self.exe)
            .args(args)
            .stdin(Stdio::null())
            .output()?;
        if output.status.success() {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "FFmpeg post-processing failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }

    fn record<P: Fn(Progress) + Send + Sync + 'static, A: Fn(u8) + Send + Sync + 'static>(
        &self,
        capture: &Capture,
        mkv: &Path,
        progress: Arc<P>,
        audio: Arc<A>,
    ) -> io::Result<Attempt> {
        let mut command = ffmpeg::command(&self.exe);
        command
            .args(ffmpeg::recording_args(
                capture,
                self.rect,
                self.settings.encoding(),
                self.microphone.as_deref(),
                self.settings.max_duration_sec,
                mkv,
            ))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        native::prepare_child(&mut command);
        let spawned_at = Instant::now();
        let mut child = command.spawn()?;
        let guard = match native::attach_child(&child) {
            Ok(guard) => guard,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let mut stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let reader = thread::spawn(move || {
            let mut report = Progress::default();
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(report) = report.parse_line(&line) {
                    progress(report);
                }
            }
            report
        });
        let logger = thread::spawn(move || {
            let mut probe = ffmpeg::VideoProbeTracker::default();
            let mut lines = VecDeque::with_capacity(12);
            for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                let text = String::from_utf8_lossy(&line);
                let trimmed = text.trim();
                let wall_us = Instant::now()
                    .saturating_duration_since(spawned_at)
                    .as_micros() as i64;
                if let Some(level) = ffmpeg::parse_audio_level_line(trimmed) {
                    probe.clear_pending();
                    audio(level);
                    continue;
                }
                if probe.feed_line(trimmed, wall_us) {
                    continue;
                }
                if ffmpeg::is_audio_metadata_line(trimmed) {
                    probe.clear_pending();
                    continue;
                }
                probe.clear_pending();
                if lines.len() == 12 {
                    lines.pop_front();
                }
                lines.push_back(trimmed.chars().take(512).collect::<String>());
            }
            let details = lines
                .into_iter()
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            (details, probe.frame0_offset_us())
        });
        let started = Instant::now();
        let mut stopping = None;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => {}
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(error);
                }
            }
            let signal = self.signal.load(Ordering::Acquire);
            if signal == CANCEL
                || stopping.is_some_and(|time: Instant| time.elapsed() >= Duration::from_secs(3))
            {
                let _ = child.kill();
                break child.wait();
            }
            if stopping.is_none()
                && (signal == STOP
                    || started.elapsed()
                        >= Duration::from_secs(u64::from(self.settings.max_duration_sec) + 2))
            {
                stopping = Some(Instant::now());
                if let Some(mut stdin) = stdin.take() {
                    let _ = stdin.write_all(b"q\n").and_then(|_| stdin.flush());
                }
            }
            thread::sleep(Duration::from_millis(30));
        };
        let _guard = guard;
        let progress = reader.join().unwrap_or_default();
        let (details, frame0_offset_us) = logger.join().unwrap_or_default();
        Ok(Attempt {
            progress,
            success: status?.success(),
            details,
            spawned_at,
            frame0_offset_us,
        })
    }
}
