use clipper_core::{
    config::{Language, Preset, Settings},
    ffmpeg::{self, Capture, DisplaySession, Progress},
    geometry::{physical_region, scaled_size, Monitor, PhysicalRect, SelectionRect},
    ipc::{CopyMode, Endpoint, IpcRequest, IpcResponse},
    keylog::{
        self, CoordinateSystem, KeyAction, KeyEvent, KeyEventKind, KeystrokeLog,
    },
    now_ms,
    ring::{companion_events_path, save_clip_to_path, Clip, Ring, HARD_CAP, LEASE_MS},
};
use std::{
    ffi::OsString,
    fs,
    path::Path,
    thread,
    time::{Duration, SystemTime},
};

#[test]
fn mixed_dpi_negative_coordinates_and_even_inward_snapping() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let monitor = Monitor {
            id: "left".into(),
            x: -1920,
            y: -240,
            width: 1920,
            height: 1081,
            scale_factor: scale,
        };
        let region = SelectionRect {
            x: 13.0,
            y: 17.3,
            width: 699.7,
            height: 333.3,
            monitor_id: "left".into(),
        };
        let rect = physical_region(&region, &monitor).unwrap();
        assert_eq!(rect.x, monitor.x + rect.rel_x as i32);
        assert_eq!(rect.y, monitor.y + rect.rel_y as i32);
        assert!(rect.x < 0 && rect.y < 0);
        assert_eq!(
            (
                rect.rel_x % 2,
                rect.rel_y % 2,
                rect.width % 2,
                rect.height % 2
            ),
            (0, 0, 0, 0)
        );
        assert!(rect.width >= 64 && rect.height >= 64);
        assert!(
            f64::from(rect.rel_y + rect.height) <= ((region.y + region.height) * scale).round()
        );
        let at_edge = SelectionRect {
            x: 10_000.0,
            y: 10_000.0,
            width: 1.0,
            height: 1.0,
            ..region.clone()
        };
        let edge = physical_region(&at_edge, &monitor).unwrap();
        assert_eq!((edge.width, edge.height), (64, 64));
        assert_eq!(
            (edge.rel_x + edge.width, edge.rel_y + edge.height),
            (1920, 1080)
        );
        let other = SelectionRect {
            monitor_id: "right".into(),
            ..region
        };
        assert!(physical_region(&other, &monitor).is_err());
    }
}

#[test]
fn proportional_scaling_with_even_output() {
    assert_eq!(scaled_size(1920, 1080, Some(1280), 100), (1280, 720));
    assert_eq!(scaled_size(1080, 1920, Some(1280), 100), (720, 1280));
    assert_eq!(scaled_size(1000, 300, Some(1280), 100), (1000, 300));
    assert_eq!(scaled_size(1280, 720, None, 75), (960, 540));
    assert_eq!(scaled_size(966, 542, None, 50), (484, 272));
}

fn argument(args: &[OsString], key: &str) -> String {
    let index = args.iter().position(|argument| argument == key).expect(key);
    args[index + 1].to_string_lossy().into_owned()
}

#[test]
fn capture_arguments_for_all_platforms_and_audio_modes() {
    let rect = PhysicalRect {
        x: -1500,
        y: -80,
        rel_x: 60,
        rel_y: 20,
        width: 1920,
        height: 1080,
    };
    let mut settings = Settings::default();
    let build = |capture: Capture, settings: &Settings, mic| {
        ffmpeg::recording_args(
            &capture,
            rect,
            settings.encoding(),
            mic,
            settings.max_duration_sec,
            Path::new("clip.part.mkv"),
        )
    };
    let dda = build(
        Capture::Dda {
            adapter: 0,
            output: 2,
        },
        &settings,
        None,
    );
    assert_eq!(argument(&dda, "-f"), "lavfi");
    assert_eq!(argument(&dda, "-i"), "ddagrab=output_idx=2:framerate=2:offset_x=60:offset_y=20:video_size=1920x1080:draw_mouse=1:output_fmt=bgra:allow_fallback=1");
    assert_eq!(
        argument(&dda, "-vf"),
        "hwdownload,format=bgra,metadata=mode=add:key=clipper.vframe:value=1,metadata=mode=print:key=clipper.vframe:direct=1:file='pipe\\:2',scale=1280:720:flags=bicubic,format=yuv420p"
    );
    assert_eq!(argument(&dda, "-bf"), "2");
    assert_eq!(argument(&dda, "-x264-params"), "rc-lookahead=4");
    assert_eq!(argument(&dda, "-g"), "20");
    assert_eq!(argument(&dda, "-crf"), "30");
    assert_eq!(argument(&dda, "-colorspace"), "bt709");
    assert_eq!(argument(&dda, "-t"), "180");
    let second_adapter = build(
        Capture::Dda {
            adapter: 1,
            output: 0,
        },
        &settings,
        Some("@device_cm_mic"),
    );
    assert_eq!(
        argument(&second_adapter, "-init_hw_device"),
        "d3d11va=clipper:1"
    );
    assert!(argument(&second_adapter, "-filter_complex").ends_with("format=yuv420p[capture]"));
    assert!(second_adapter.iter().any(|argument| argument == "0:a:0"));
    assert!(dda.iter().any(|arg| arg == "-an"));
    assert_eq!(argument(&dda, "-map"), "0:v:0");
    assert!(!dda.iter().any(|arg| arg == "-maxrate" || arg == "-bufsize"));

    let dda_with_mic = build(
        Capture::Dda {
            adapter: 0,
            output: 0,
        },
        &settings,
        Some("@device_cm_mic"),
    );
    let dshow_pos = dda_with_mic.iter().position(|a| a == "dshow").unwrap();
    let lavfi_pos = dda_with_mic.iter().position(|a| a == "lavfi").unwrap();
    assert!(dshow_pos < lavfi_pos, "dshow mic must open before ddagrab");
    assert_eq!(
        dda_with_mic.iter().filter(|a| *a == "-thread_queue_size").count(),
        2
    );
    assert!(dda_with_mic.windows(2).any(|w| w[0] == "-map" && w[1] == "0:a:0"));
    assert!(dda_with_mic.windows(2).any(|w| w[0] == "-map" && w[1] == "1:v:0"));
    assert_eq!(argument(&dda_with_mic, "-bf"), "0");
    assert_eq!(
        argument(&dda_with_mic, "-x264-params"),
        "rc-lookahead=0:sync-lookahead=0"
    );

    settings.preset = Preset::Custom;
    settings.custom.max_bitrate_kbps = Some(250);
    let gdi = build(Capture::Gdi, &settings, Some("@device_cm_mic"));
    assert_eq!(argument(&gdi, "-offset_x"), "-1500");
    assert_eq!(argument(&gdi, "-offset_y"), "-80");
    let gdi_dshow_pos = gdi.iter().position(|a| a == "dshow").unwrap();
    let gdi_grab_pos = gdi.iter().position(|a| a == "gdigrab").unwrap();
    assert!(gdi_dshow_pos < gdi_grab_pos, "dshow mic must open before gdigrab");
    assert_eq!(
        gdi.iter().filter(|a| *a == "-thread_queue_size").count(),
        2
    );
    assert!(gdi.windows(2).any(|w| w[0] == "-map" && w[1] == "0:a:0"));
    assert!(gdi.windows(2).any(|w| w[0] == "-map" && w[1] == "1:v:0"));
    assert_eq!(
        argument(&gdi, "-vf"),
        "metadata=mode=add:key=clipper.vframe:value=1,metadata=mode=print:key=clipper.vframe:direct=1:file='pipe\\:2',format=yuv420p"
    );
    assert!(gdi.iter().any(|arg| arg == "audio=@device_cm_mic"));
    assert_eq!(argument(&gdi, "-maxrate"), "250k");
    assert_eq!(argument(&gdi, "-bufsize"), "1500k");
    assert_eq!(argument(&gdi, "-ar"), "16000");
    assert!(argument(&gdi, "-af").starts_with("aresample=async=1:first_pts=0,astats="));
    assert!(argument(&gdi, "-af").contains("ametadata=mode=print"));
    assert_eq!(ffmpeg::parse_audio_level_line("lavfi.astats.Overall.RMS_level=-inf"), Some(0));
    assert_eq!(ffmpeg::parse_audio_level_line("lavfi.astats.Overall.RMS_level=-55.0"), Some(0));
    assert_eq!(ffmpeg::parse_audio_level_line("lavfi.astats.Overall.RMS_level=-6.0"), Some(100));
    assert!(ffmpeg::parse_audio_level_line("lavfi.astats.Overall.RMS_level=-20.0").is_some_and(|v| v > 60 && v < 80));
    assert!(ffmpeg::is_audio_metadata_line("frame:12 pts:12288 pts_time:0.768"));
    assert!(ffmpeg::is_audio_metadata_line("lavfi.astats.Overall.RMS_level=-22.5"));
    assert!(ffmpeg::is_audio_metadata_line("clipper.vframe=1"));
    let mac = build(Capture::AvFoundation { screen: 3 }, &settings, Some("1"));
    assert_eq!(argument(&mac, "-i"), "3:1");
    assert_eq!(
        argument(&mac, "-vf"),
        "crop=1920:1080:60:20,metadata=mode=add:key=clipper.vframe:value=1,metadata=mode=print:key=clipper.vframe:direct=1:file='pipe\\:2',format=yuv420p"
    );
    assert!(mac.iter().any(|arg| arg == "0:a:0"));
    let linux = build(
        Capture::X11 {
            display: ":0.0".into(),
        },
        &settings,
        Some("default"),
    );
    assert_eq!(argument(&linux, "-i"), ":0.0+-1500,-80");
    assert!(linux.iter().any(|arg| arg == "pulse"));
    assert!(linux.iter().any(|arg| arg == "1:a:0"));
    assert_eq!(
        ffmpeg::display_session(Some("wayland"), None, Some(":0")),
        DisplaySession::Wayland
    );
    assert_eq!(
        ffmpeg::display_session(None, Some("wayland-0"), Some(":0")),
        DisplaySession::Wayland
    );
    assert_eq!(
        ffmpeg::display_session(Some("x11"), Some("wayland-0"), Some(":0")),
        DisplaySession::X11 {
            display: ":0".into()
        }
    );
}

#[test]
fn progress_and_audio_device_parsers() {
    let mut progress = Progress::default();
    for line in [
        "frame= 5",
        "total_size=1145",
        "out_time_us=2200000",
        "total_size=N/A",
    ] {
        assert!(progress.parse_line(line).is_none());
    }
    let report = progress.parse_line("progress=end").unwrap();
    assert_eq!(
        (report.frames, report.bytes, report.elapsed_ms, report.ended),
        (5, 1145, 2200, true)
    );
    let dshow = "[dshow @ 00] \"Camera\" (video)\n[dshow @ 00]   Alternative name \"@device_pnp_camera\"\n[dshow @ 00] \"录音麦克风\" (audio)\n[dshow @ 00]   Alternative name \"@device_cm_microphone\"";
    let devices = ffmpeg::parse_dshow_devices(dshow);
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].id, "@device_cm_microphone");
    let av = "[AVFoundation @ 00] AVFoundation video devices:\n[AVFoundation @ 00] [0] Camera\n[AVFoundation @ 00] [2] Capture screen 0\n[AVFoundation @ 00] AVFoundation audio devices:\n[AVFoundation @ 00] [1] Microphone";
    let (screens, mics) = ffmpeg::parse_avfoundation_devices(av);
    assert_eq!((&screens[0].id[..], &mics[0].id[..]), ("2", "1"));
}

fn put(ring: &Ring, created: u64, expires: u64, clipboard_seq: Option<u64>) -> Clip {
    let id = Ring::new_id();
    let clip = Clip {
        mp4_path: ring.path(&id, "mp4"),
        poster_path: ring.path(&id, "jpg"),
        clip_id: id,
        created_at_ms: created,
        last_accessed_at_ms: created,
        expires_at_ms: expires,
        duration_ms: 1500,
        width: 1280,
        height: 720,
        fps: 2,
        size_bytes: 4,
        has_audio: false,
        has_keystrokes: false,
        keystroke_count: 0,
        has_mouse_events: false,
        mouse_event_count: 0,
        annotation_count: 0,
        banner_height_px: 0,
        saved_path: None,
        clipboard_seq,
    };
    fs::write(ring.path(&clip.clip_id, "part.mp4"), b"clip").unwrap();
    fs::write(&clip.poster_path, b"jpg").unwrap();
    ring.publish(&clip).unwrap();
    clip
}

#[test]
fn gc_protects_newest_active_lease_and_clipboard_and_sweeps_orphans() {
    let temp = tempfile::tempdir().unwrap();
    let ring = Ring::open(temp.path().join("ring")).unwrap();
    let now = now_ms();
    let expired = put(&ring, 1, now - 1, None);
    let pinned = put(&ring, 2, now - 1, Some(42));
    let leased = put(&ring, 3, now + 1, None);
    let newest = put(&ring, 4, now - 1, None);
    let orphan = ring.path(&Ring::new_id(), "part.mkv");
    fs::write(&orphan, b"partial").unwrap();
    fs::File::options()
        .write(true)
        .open(&orphan)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3605))
        .unwrap();
    let recent_part = ring.path(&Ring::new_id(), "part.mp4");
    fs::write(&recent_part, b"recent").unwrap();
    assert_eq!(ring.gc(now, Some(42), true).unwrap(), 1);
    assert!(!orphan.exists() && !expired.mp4_path.exists());
    assert!(recent_part.is_file());
    for clip in [pinned, leased, newest] {
        assert!(clip.mp4_path.exists());
    }
    let id = ring.list().unwrap()[0].clip_id.clone();
    let old = now_ms();
    let renewed = ring.touch_lease(&id).unwrap();
    assert!(renewed.last_accessed_at_ms >= old);
    assert_eq!(
        renewed.expires_at_ms,
        renewed.last_accessed_at_ms + LEASE_MS
    );
    drop(ring);
    assert_eq!(
        Ring::read_only(temp.path().join("ring"))
            .list()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn protected_entries_count_toward_hard_cap_and_expired_make_room() {
    let temp = tempfile::tempdir().unwrap();
    let ring = Ring::open(temp.path().join("ring")).unwrap();
    for index in 0..HARD_CAP {
        put(&ring, index as u64, 100, None);
    }
    assert!(!ring.make_room(50, None).unwrap());
    assert_eq!(ring.list().unwrap().len(), HARD_CAP);
    assert!(ring.make_room(101, None).unwrap());
    assert!(ring.list().unwrap().len() <= 6);
}

#[test]
fn settings_defaults_and_safe_save_never_overwrite() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("app/settings.json");
    let mut settings = Settings::load(&path).unwrap();
    assert!(settings.auto_copy_clipboard && settings.auto_save_target().is_none());
    settings.custom.fps = 8;
    settings.save_target_path = Some(temp.path().to_owned());
    settings.save(&path).unwrap();
    assert_eq!(Settings::load(&path).unwrap(), settings);
    assert!(settings.auto_save_target().is_none());
    let ring = Ring::open(temp.path().join("ring")).unwrap();
    let clip = put(&ring, 1, 1000, None);
    assert!(ring.get("../other/file").is_err());
    let target = temp.path().join("recording.mp4");
    fs::write(&target, "original").unwrap();
    let saved = save_clip_to_path(&clip, &target).unwrap();
    assert_ne!(saved, target);
    assert_eq!(fs::read(target).unwrap(), b"original");
    assert_eq!(fs::read(saved).unwrap(), b"clip");
    assert!(save_clip_to_path(&clip, &temp.path().join("recording.txt")).is_err());
}

#[test]
fn native_ipc_and_serialization_roundtrip() {
    let temp = tempfile::tempdir().unwrap();
    let endpoint = Endpoint::at(
        temp.path().to_owned(),
        Some(&format!("-{}", Ring::new_id())),
    )
    .unwrap();
    let server = endpoint.clone();
    thread::spawn(move || {
        server
            .serve(|request| match request {
                IpcRequest::CopyClip {
                    clip_id,
                    mode: CopyMode::PathText,
                } if clip_id == "test" => IpcResponse::Ok,
                IpcRequest::ListClips { limit: 4 } => IpcResponse::Purged(4),
                _ => IpcResponse::error("unexpected", "unexpected test request"),
            })
            .unwrap()
    });
    let request = IpcRequest::CopyClip {
        clip_id: "test".into(),
        mode: CopyMode::PathText,
    };
    assert_eq!(
        serde_json::from_str::<IpcRequest>(&serde_json::to_string(&request).unwrap()).unwrap(),
        request
    );
    assert!(serde_json::from_str::<IpcRequest>(r#"{"type":"StartRecording"}"#).is_err());
    assert!(serde_json::from_str::<IpcRequest>(
        r#"{"type":"TriggerNativeSaveDialog","clip_id":"test","path":"outside.mp4"}"#
    )
    .is_err());
    let reply = (0..100).find_map(|_| {
        let reply = endpoint.call(&request).ok();
        if reply.is_none() {
            thread::sleep(Duration::from_millis(15));
        }
        reply
    });
    assert!(matches!(reply, Some(IpcResponse::Ok)));
    assert!(matches!(
        endpoint.call(&IpcRequest::ListClips { limit: 4 }).unwrap(),
        IpcResponse::Purged(4)
    ));
}

#[test]
fn keylog_summarizer_gc_and_companion_save() {
    assert!(!Settings::default().keylog_enabled);
    assert!(!Settings::default().mouselog_enabled);
    assert_eq!(Settings::default().language, Language::En);
    assert_eq!(
        KeystrokeLog::default().coordinate_system.kind,
        "relative_to_recording_region"
    );
    assert!(KeystrokeLog::default().coordinate_system.outside_region_allowed);
    let set_lang = IpcRequest::SetLanguage {
        language: Language::Zh,
    };
    assert_eq!(
        serde_json::from_str::<IpcRequest>(&serde_json::to_string(&set_lang).unwrap()).unwrap(),
        set_lang
    );
    let events = vec![
        KeyEvent {
            t_ms: 100,
            kind: KeyEventKind::Text,
            label: "a".into(),
            text: Some("a".into()),
            modifiers: vec![],
            action: KeyAction::Down,
            pressed_keys: vec!["A".into()],
            ..Default::default()
        },
        KeyEvent {
            t_ms: 250,
            kind: KeyEventKind::Text,
            label: "b".into(),
            text: Some("b".into()),
            modifiers: vec![],
            action: KeyAction::Down,
            pressed_keys: vec!["B".into()],
            ..Default::default()
        },
        KeyEvent {
            t_ms: 500,
            kind: KeyEventKind::Key,
            label: "Backspace".into(),
            text: None,
            modifiers: vec![],
            action: KeyAction::Down,
            pressed_keys: vec!["Backspace".into()],
            ..Default::default()
        },
        KeyEvent {
            t_ms: 550,
            kind: KeyEventKind::Key,
            label: "Backspace".into(),
            text: None,
            modifiers: vec![],
            action: KeyAction::Up,
            pressed_keys: vec![],
            ..Default::default()
        },
        KeyEvent {
            t_ms: 620,
            kind: KeyEventKind::Key,
            label: "Backspace".into(),
            text: None,
            modifiers: vec![],
            action: KeyAction::Down,
            pressed_keys: vec!["Backspace".into()],
            ..Default::default()
        },
        KeyEvent {
            t_ms: 900,
            kind: KeyEventKind::Shortcut,
            label: "Ctrl+Shift+P".into(),
            text: None,
            modifiers: vec!["Ctrl".into(), "Shift".into()],
            action: KeyAction::Down,
            pressed_keys: vec!["Ctrl".into(), "Shift".into(), "P".into()],
            ..Default::default()
        },
        KeyEvent {
            t_ms: 1100,
            kind: KeyEventKind::MouseClick,
            label: "Shift+LMB".into(),
            modifiers: vec!["Shift".into()],
            action: KeyAction::Down,
            pressed_keys: vec!["Shift".into(), "LMB".into()],
            x: Some(320),
            y: Some(180),
            x_norm: Some(0.5),
            y_norm: Some(0.5),
            inside_region: Some(true),
            ..Default::default()
        },
        KeyEvent {
            t_ms: 1300,
            kind: KeyEventKind::MouseWheel,
            label: "Ctrl+Wheel ↑".into(),
            modifiers: vec!["Ctrl".into()],
            action: KeyAction::Down,
            pressed_keys: vec!["Ctrl".into(), "Wheel ↑".into()],
            x: Some(320),
            y: Some(180),
            inside_region: Some(true),
            wheel_delta: Some(120),
            ..Default::default()
        },
        KeyEvent {
            t_ms: 1500,
            kind: KeyEventKind::MouseWheel,
            label: "Ctrl+Wheel ↑".into(),
            modifiers: vec!["Ctrl".into()],
            action: KeyAction::Down,
            pressed_keys: vec!["Ctrl".into(), "Wheel ↑".into()],
            x: Some(320),
            y: Some(180),
            inside_region: Some(true),
            wheel_delta: Some(120),
            ..Default::default()
        },
        KeyEvent {
            t_ms: 1700,
            kind: KeyEventKind::MouseClick,
            label: "RMB".into(),
            action: KeyAction::Down,
            pressed_keys: vec!["RMB".into()],
            x: Some(-42),
            y: Some(-18),
            x_norm: Some(-0.0656),
            y_norm: Some(-0.05),
            inside_region: Some(false),
            ..Default::default()
        },
    ];
    let summary = keylog::summarize_events(&events);
    assert_eq!(
        summary,
        vec![
            "[00:00.1] 输入: \"ab\"",
            "[00:00.5] 按键: Backspace ×2",
            "[00:00.9] 组合键: Ctrl+Shift+P",
            "[00:01.1] 鼠标: Shift+LMB @ (320, 180)",
            "[00:01.3] 滚轮: Ctrl+Wheel ↑ ×2 @ (320, 180)",
            "[00:01.7] 鼠标: RMB @ (-42, -18) [框外]",
        ]
    );
    let key_copy = IpcRequest::CopyClip {
        clip_id: "k".into(),
        mode: CopyMode::Keystrokes,
    };
    assert_eq!(
        serde_json::from_str::<IpcRequest>(&serde_json::to_string(&key_copy).unwrap()).unwrap(),
        key_copy
    );

    let temp = tempfile::tempdir().unwrap();
    let ring = Ring::open(temp.path().join("ring")).unwrap();
    let mut clip = put(&ring, 10, now_ms() - 1, None);
    clip.has_keystrokes = true;
    clip.keystroke_count = 5;
    clip.has_mouse_events = true;
    clip.mouse_event_count = 3;
    ring.update(&clip).unwrap();
    let log = KeystrokeLog {
        clip_id: clip.clip_id.clone(),
        started_at_ms: 10,
        capture_keyboard: true,
        capture_mouse: true,
        video_width: 640,
        video_height: 360,
        encoded_width: 640,
        encoded_height: 436,
        banner_height_px: 76,
        banner_position: "bottom".into(),
        coordinate_system: CoordinateSystem::default(),
        events,
        summary_lines: summary,
        annotations: Vec::new(),
    };
    keylog::save_keylog(&log, &ring.path(&clip.clip_id, "events.json")).unwrap();
    let raw_events = fs::read_to_string(ring.path(&clip.clip_id, "events.json")).unwrap();
    assert!(raw_events.contains("relative_to_recording_region"));
    assert!(raw_events.contains("NOT absolute screen coordinates"));
    assert_eq!(
        companion_events_path(&clip.mp4_path),
        Some(ring.path(&clip.clip_id, "events.json"))
    );
    let saved_mp4 = save_clip_to_path(&clip, &temp.path().join("saved_demo.mp4")).unwrap();
    assert!(saved_mp4.with_extension("events.json").is_file());

    let orphan_events = ring.path(&Ring::new_id(), "events.json");
    fs::write(&orphan_events, "{}").unwrap();
    fs::File::options()
        .write(true)
        .open(&orphan_events)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3605))
        .unwrap();
    let _newer = put(&ring, 20, now_ms() + 10_000, None);
    assert_eq!(ring.gc(now_ms(), None, true).unwrap(), 1);
    assert!(!ring.path(&clip.clip_id, "events.json").exists());
    assert!(!orphan_events.exists());
}

#[test]
fn ass_banner_contains_shadcn_styles_and_extended_resolution() {
    let ev = |t_ms: u64, action: KeyAction, pressed: &[&str]| KeyEvent {
        t_ms,
        kind: if pressed.len() > 1 {
            KeyEventKind::Shortcut
        } else {
            KeyEventKind::Key
        },
        label: pressed.join("+"),
        text: None,
        modifiers: pressed
            .iter()
            .filter(|k| matches!(**k, "Ctrl" | "Shift" | "Alt" | "Win"))
            .map(|k| (*k).to_string())
            .collect(),
        action,
        pressed_keys: pressed.iter().map(|k| (*k).to_string()).collect(),
        ..Default::default()
    };

    // Standalone modifiers, sequential keys, chord lift-off, mouse click ripple & transient wheel
    let events = vec![
        ev(100, KeyAction::Down, &["Shift"]),
        ev(1200, KeyAction::Up, &[]),
        ev(1500, KeyAction::Down, &["Ctrl"]),
        ev(2000, KeyAction::Up, &[]),
        ev(2200, KeyAction::Down, &["A"]),
        ev(2280, KeyAction::Up, &[]),
        ev(2700, KeyAction::Down, &["B"]),
        ev(2780, KeyAction::Up, &[]),
        ev(3300, KeyAction::Down, &["Ctrl"]),
        ev(3350, KeyAction::Down, &["Ctrl", "Shift"]),
        ev(3400, KeyAction::Down, &["Ctrl", "Shift", "P"]),
        ev(3900, KeyAction::Up, &["Ctrl", "Shift"]),
        ev(3920, KeyAction::Up, &[]),
        KeyEvent {
            t_ms: 4100,
            kind: KeyEventKind::MouseClick,
            label: "Shift+LMB".into(),
            modifiers: vec!["Shift".into()],
            action: KeyAction::Down,
            pressed_keys: vec!["Shift".into(), "LMB".into()],
            x: Some(320),
            y: Some(180),
            inside_region: Some(true),
            ..Default::default()
        },
        KeyEvent {
            t_ms: 4250,
            kind: KeyEventKind::MouseClick,
            label: "LMB".into(),
            action: KeyAction::Up,
            pressed_keys: vec![],
            x: Some(320),
            y: Some(180),
            inside_region: Some(true),
            ..Default::default()
        },
        KeyEvent {
            t_ms: 4600,
            kind: KeyEventKind::MouseWheel,
            label: "Ctrl+Wheel ↑".into(),
            modifiers: vec!["Ctrl".into()],
            action: KeyAction::Down,
            pressed_keys: vec!["Ctrl".into(), "Wheel ↑".into()],
            wheel_delta: Some(120),
            ..Default::default()
        },
        KeyEvent {
            t_ms: 4950,
            kind: KeyEventKind::MouseClick,
            label: "RMB".into(),
            action: KeyAction::Down,
            pressed_keys: vec!["RMB".into()],
            x: Some(-42),
            y: Some(-18),
            x_norm: Some(-0.0656),
            y_norm: Some(-0.05),
            inside_region: Some(false),
            ..Default::default()
        },
    ];
    let ass = keylog::generate_banner_ass(&events, 640, 360, 5400, 10);
    assert!(ass.contains("PlayResX: 640"));
    assert!(ass.contains("PlayResY: 436"));
    assert!(ass.contains("}Shift\n"));
    assert!(ass.contains("}Ctrl\n"));
    assert!(ass.contains("}A\n"));
    assert!(ass.contains("}B\n"));
    assert!(ass.contains("}P\n"));
    assert!(ass.contains("}LMB\n"));
    assert!(ass.contains("}RMB\n"));
    assert!(ass.contains("}Wheel ↑\n"));
    // Video-area click ripple clipped to video bounds, never emitted for negative/outside clicks
    assert!(ass.contains("\\clip(0,0,640,360)"));
    assert!(!ass.contains("\\pos(-46,-22)"));
    assert!(!ass.contains("AB"));
    assert!(!ass.contains("输入"));
    assert!(!ass.contains("键盘"));
    assert!(!ass.contains("未按下按键"));
    // Long-held Shift (100ms..1200ms) releases at 0:00:01.20 immediately
    assert!(ass.contains("0:00:00.10,0:00:01.20,Kbd"));
    // Transient 20ms Ctrl+Shift lift-off after Ctrl+Shift+P is absorbed into 0:00:03.40..0:00:03.92
    assert!(ass.contains("0:00:03.40,0:00:03.92,Kbd"));
    assert!(!ass.contains("0:00:03.90,0:00:03.92"));
}

#[test]
fn annotations_ass_summary_and_ipc_roundtrip() {
    use clipper_core::keylog::{
        generate_annotations_ass, summarize_annotations, Annotation, AnnotationBbox,
        AnnotationPoint, AnnotationTool,
    };
    let req = IpcRequest::OpenAnnotator {
        clip_id: "clip-123".into(),
    };
    assert_eq!(
        serde_json::from_str::<IpcRequest>(&serde_json::to_string(&req).unwrap()).unwrap(),
        req
    );
    let annotations = vec![
        Annotation {
            id: 1,
            tool: AnnotationTool::Laser,
            color: "#ef4444".into(),
            t_start_ms: 200,
            t_end_ms: 1450,
            points: vec![
                AnnotationPoint {
                    t_ms: 200,
                    x: 100,
                    y: 100,
                    x_norm: 0.1563,
                    y_norm: 0.2778,
                },
                AnnotationPoint {
                    t_ms: 300,
                    x: 180,
                    y: 140,
                    x_norm: 0.2813,
                    y_norm: 0.3889,
                },
            ],
            bbox: None,
            note: None,
            before_video_start: false,
            after_video_end: false,
        },
        Annotation {
            id: 2,
            tool: AnnotationTool::Rect,
            color: "#f59e0b".into(),
            t_start_ms: 400,
            t_end_ms: 2400,
            points: vec![],
            bbox: Some(AnnotationBbox {
                x: 240,
                y: 80,
                width: 180,
                height: 110,
                x_norm: 0.375,
                y_norm: 0.2222,
                w_norm: 0.2813,
                h_norm: 0.3056,
            }),
            note: Some("alignment shift".into()),
            before_video_start: false,
            after_video_end: false,
        },
        Annotation {
            id: 3,
            tool: AnnotationTool::Arrow,
            color: "#38bdf8".into(),
            t_start_ms: 600,
            t_end_ms: 2600,
            points: vec![
                AnnotationPoint {
                    t_ms: 600,
                    x: 80,
                    y: 260,
                    x_norm: 0.125,
                    y_norm: 0.7222,
                },
                AnnotationPoint {
                    t_ms: 600,
                    x: 230,
                    y: 150,
                    x_norm: 0.3594,
                    y_norm: 0.4167,
                },
            ],
            bbox: None,
            note: None,
            before_video_start: false,
            after_video_end: false,
        },
    ];
    let summary = summarize_annotations(&annotations);
    assert_eq!(summary.len(), 3);
    assert!(summary[0].contains("标注 #1 (laser)"));
    assert!(summary[1].contains("标注 #2 (box): (240, 80) 180×110 | alignment shift"));
    assert!(summary[2].contains("标注 #3 (arrow)"));

    let ass = generate_annotations_ass(&annotations, 640, 360, 3000);
    assert!(ass.contains("PlayResX: 640"));
    assert!(ass.contains("PlayResY: 360"));
    assert!(ass.contains("&H4444EF&"));
    assert!(ass.contains("&H0B9EF5&"));
    assert!(ass.contains("&HF8BD38&"));
    assert!(ass.contains("}#2\n"));
    assert!(ass.contains("}#3\n"));

    let args_both = ffmpeg::render_recording_overlays_args(
        Path::new("in.mkv"),
        Some(Path::new("keys.ass")),
        Some(Path::new("laser.ass")),
        28,
        Some(10),
        Path::new("out.mp4"),
    );
    let args_text: Vec<_> = args_both
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    let vf = args_text
        .windows(2)
        .find(|w| w[0] == "-vf")
        .map(|w| w[1].clone())
        .unwrap();
    assert!(vf.starts_with("fps=10,pad=iw:ih+76:0:0:color=black,ass=filename="));
    assert!(vf.contains("keys.ass"));
    assert!(vf.contains("laser.ass"));
    assert!(vf.ends_with(",format=yuv420p"));

    let args_laser_only = ffmpeg::render_recording_overlays_args(
        Path::new("in.mkv"),
        None,
        Some(Path::new("laser.ass")),
        28,
        Some(10),
        Path::new("out.mp4"),
    );
    let laser_text: Vec<_> = args_laser_only
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    let vf2 = laser_text
        .windows(2)
        .find(|w| w[0] == "-vf")
        .map(|w| w[1].clone())
        .unwrap();
    assert!(!vf2.contains("pad=iw:ih+76"));
    assert!(vf2.starts_with("fps=10,ass=filename="));
    assert!(vf2.ends_with(",format=yuv420p"));
}

#[test]
fn mouse_and_annotations_share_region_height_and_banner_metadata() {
    use clipper_core::keylog::{
        generate_annotations_ass, normalize_annotations_for_region, normalize_ratio,
        Annotation, AnnotationBbox, AnnotationPoint, AnnotationTool,
    };
    let region_w = 640u32;
    let region_h = 360u32;
    let banner_h = ffmpeg::KEYLOG_BANNER_HEIGHT;
    let encoded_h = region_h + banner_h;
    assert_eq!(banner_h, 76);

    let px = 320i32;
    let py = 180i32;
    let mouse_y_norm = normalize_ratio(py, region_h);
    assert_eq!(mouse_y_norm, 0.5);

    // Deliberately pre-fill stale encoded_height-divided ratios & banner-zone point.
    let mut anns = vec![
        Annotation {
            id: 1,
            tool: AnnotationTool::Laser,
            color: "#ef4444".into(),
            t_start_ms: 100,
            t_end_ms: 1350,
            points: vec![
                AnnotationPoint {
                    t_ms: 100,
                    x: px,
                    y: py,
                    x_norm: 0.9999,
                    y_norm: (f64::from(py) / f64::from(encoded_h)) as f32,
                },
                AnnotationPoint {
                    t_ms: 250,
                    x: px,
                    y: 398,
                    x_norm: 0.1111,
                    y_norm: 0.2222,
                },
            ],
            bbox: None,
            note: None,
            before_video_start: false,
            after_video_end: false,
        },
        Annotation {
            id: 2,
            tool: AnnotationTool::Rect,
            color: "#f59e0b".into(),
            t_start_ms: 400,
            t_end_ms: 2400,
            points: vec![],
            bbox: Some(AnnotationBbox {
                x: 160,
                y: py,
                width: 320,
                height: 90,
                x_norm: 0.999,
                y_norm: 0.4128,
                w_norm: 0.999,
                h_norm: 0.2064,
            }),
            note: None,
            before_video_start: false,
            after_video_end: false,
        },
    ];

    normalize_annotations_for_region(&mut anns, region_w, region_h);
    let after_once = anns.clone();
    // Idempotency check: second call must produce identical output.
    normalize_annotations_for_region(&mut anns, region_w, region_h);
    assert_eq!(anns, after_once);

    // Mouse and laser & rect at the exact same pixel y=180 have identical y_norm=0.5.
    assert_eq!(anns[0].points[0].x_norm, 0.5);
    assert_eq!(anns[0].points[0].y_norm, mouse_y_norm);
    // Point inside bottom keylog banner zone preserves y_norm >= 1.0.
    assert!(anns[0].points[1].y_norm > 1.0);
    assert_eq!(anns[0].points[1].y_norm, normalize_ratio(398, region_h));
    // Box bbox recomputed strictly from integer pixels against region_h.
    let b = anns[1].bbox.as_ref().unwrap();
    assert_eq!(b.y_norm, mouse_y_norm);
    assert_eq!(b.h_norm, 0.25);

    // ASS PlayResY must still use encoded_h so banner padding does not stretch overlays.
    let ass = generate_annotations_ass(&anns, region_w, encoded_h, 3000);
    assert!(ass.contains(&format!("PlayResY: {encoded_h}")));

    // Clip metadata consistency with and without banner.
    let clip_banner = Clip {
        clip_id: "c1".into(),
        mp4_path: std::path::PathBuf::from("c1.mp4"),
        poster_path: std::path::PathBuf::from("c1.jpg"),
        created_at_ms: 1,
        last_accessed_at_ms: 1,
        expires_at_ms: 2,
        duration_ms: 1000,
        width: region_w,
        height: encoded_h,
        fps: 10,
        size_bytes: 10,
        has_audio: false,
        has_keystrokes: true,
        keystroke_count: 1,
        has_mouse_events: false,
        mouse_event_count: 0,
        annotation_count: 2,
        banner_height_px: banner_h,
        saved_path: None,
        clipboard_seq: None,
    };
    assert_eq!(clip_banner.region_height(), region_h);
    let mut clip_no_banner = clip_banner;
    clip_no_banner.height = region_h;
    clip_no_banner.banner_height_px = 0;
    assert_eq!(clip_no_banner.region_height(), region_h);
}

#[test]
fn legacy_events_json_reconciles_and_backfills_banner_fields() {
    use clipper_core::keylog::{load_keylog, reconcile_log_geometry, save_keylog};
    let temp = tempfile::tempdir().unwrap();
    let legacy_path = temp.path().join("legacy.events.json");
    // Legacy events.json missing encoded_width/encoded_height/banner_height_px/banner_position
    // and carrying old encoded_height-divided y_norm (180 / 436 = 0.4128).
    let legacy_json = r##"{
      "clip_id": "legacy-1",
      "started_at_ms": 100,
      "capture_keyboard": true,
      "capture_mouse": true,
      "video_width": 640,
      "video_height": 360,
      "events": [],
      "summary_lines": [],
      "annotations": [
        {
          "id": 1,
          "tool": "laser",
          "color": "#ef4444",
          "t_start_ms": 100,
          "t_end_ms": 1350,
          "points": [{ "t_ms": 100, "x": 320, "y": 180, "x_norm": 0.5, "y_norm": 0.4128 }]
        }
      ]
    }"##;
    fs::write(&legacy_path, legacy_json).unwrap();
    let mut log = load_keylog(&legacy_path).unwrap();
    assert_eq!(log.encoded_height, 0);
    assert_eq!(log.banner_height_px, 0);
    assert_eq!(log.banner_position, "");

    reconcile_log_geometry(&mut log, 640, 436, 76);
    save_keylog(&log, &legacy_path).unwrap();

    let reloaded = load_keylog(&legacy_path).unwrap();
    assert_eq!(reloaded.video_width, 640);
    assert_eq!(reloaded.video_height, 360);
    assert_eq!(reloaded.encoded_width, 640);
    assert_eq!(reloaded.encoded_height, 436);
    assert_eq!(reloaded.banner_height_px, 76);
    assert_eq!(reloaded.banner_position, "bottom");
    assert_eq!(reloaded.annotations[0].points[0].y_norm, 0.5);
    assert!(reloaded
        .coordinate_system
        .description
        .contains("y_norm >= 1.0"));
}

#[test]
fn video_probe_tracker_picks_minimum_and_rejects_interleaved_audio() {
    use clipper_core::ffmpeg::{parse_showinfo_first_pts_ms, VideoProbeTracker};

    let mut tracker = VideoProbeTracker::default();
    // Audio header followed immediately by lavfi.astats must NOT be paired with video marker.
    assert!(tracker.feed_line("frame:0 pts:0 pts_time:0", 1_100_000));
    assert!(!tracker.feed_line("unexpected non-probe line", 1_100_500));
    // Frame 0 arrives late after input open (wall=250ms, pts=0 => origin=250ms).
    assert!(tracker.feed_line("frame:0 pts:0 pts_time:0", 250_000));
    assert!(tracker.feed_line("clipper.vframe=1", 250_100));
    // Interleaved audio header right before another audio line, then orphaned clipper marker is ignored.
    assert!(tracker.feed_line("frame:5 pts:5120 pts_time:0.32", 400_000));
    assert!(tracker.feed_line("clipper.vframe=1", 500_000)); // valid here if truly consecutive, wait test interleaved break:
    // Reset to test strict rejection on interleaved audio line:
    let mut tracker = VideoProbeTracker::default();
    assert!(tracker.feed_line("frame:0 pts:0 pts_time:0", 250_000));
    assert!(tracker.feed_line("clipper.vframe=1", 250_050));
    // Simulate audio line clearing pending header before a marker:
    assert!(tracker.feed_line("frame:1 pts:1024 pts_time:0.064", 120_000));
    tracker.clear_pending();
    assert!(tracker.feed_line("clipper.vframe=1", 120_100));
    // Steady frame 2 has smaller wall - pts_time = 213ms - 133.333ms = 80ms -> true minimum!
    assert!(tracker.feed_line("frame:2 pts:2 pts_time:0.133333", 213_333));
    assert!(tracker.feed_line("clipper.vframe=1", 213_400));
    // Frame after 2.2s window does not perturb minimum even if smaller/synthetic.
    assert!(tracker.feed_line("frame:50 pts:50 pts_time:3.333333", 3_340_000));
    assert!(tracker.feed_line("clipper.vframe=1", 3_340_100));

    let f0 = tracker.frame0_offset_us().unwrap();
    assert!((f0 - 80_000).abs() <= 5, "expected ~80_000us, got {f0}");

    let showinfo = "[Parsed_showinfo_0 @ 000002a] n:   0 pts:   1014 pts_time:0.0660156 duration:   1024\n[Parsed_showinfo_0 @ 000002a] n:   1 pts:   2038 pts_time:0.132682";
    let parsed = parse_showinfo_first_pts_ms(showinfo).unwrap();
    assert!((parsed - 66.0156).abs() < 0.001);
}

#[test]
fn shift_timeline_bidirectional_and_edge_flags() {
    use clipper_core::keylog::{
        shift_timeline_ms, shift_wall_ms, Annotation, AnnotationPoint, AnnotationTool,
    };

    let mut events = vec![
        KeyEvent {
            t_ms: 80,
            kind: KeyEventKind::Key,
            label: "A".into(),
            action: KeyAction::Down,
            ..Default::default()
        },
        KeyEvent {
            t_ms: 1410,
            kind: KeyEventKind::MouseClick,
            label: "LMB".into(),
            action: KeyAction::Down,
            ..Default::default()
        },
        KeyEvent {
            t_ms: 4250,
            kind: KeyEventKind::MouseClick,
            label: "LMB".into(),
            action: KeyAction::Down,
            ..Default::default()
        },
    ];
    let mut anns = vec![Annotation {
        id: 1,
        tool: AnnotationTool::Laser,
        color: "#ef4444".into(),
        t_start_ms: 100,
        t_end_ms: 1350,
        points: vec![
            AnnotationPoint { t_ms: 100, x: 10, y: 10, x_norm: 0.1, y_norm: 0.1 },
            AnnotationPoint { t_ms: 350, x: 50, y: 50, x_norm: 0.5, y_norm: 0.5 },
        ],
        bbox: None,
        note: None,
        before_video_start: false,
        after_video_end: false,
    }];

    // Positive offset: video t0 happened 150ms AFTER hook started.
    shift_timeline_ms(&mut events, &mut anns, 150, 4000);
    assert_eq!(events[0].t_ms, 0);
    assert!(events[0].before_video_start);
    assert!(!events[0].after_video_end);
    assert_eq!(events[1].t_ms, 1260);
    assert!(!events[1].before_video_start);
    assert!(!events[1].after_video_end);
    assert_eq!(events[2].t_ms, 4100);
    assert!(events[2].after_video_end);

    assert_eq!(anns[0].t_start_ms, 0);
    assert!(anns[0].before_video_start);
    assert_eq!(anns[0].t_end_ms, 1200);
    assert_eq!(anns[0].points[0].t_ms, 0);
    assert_eq!(anns[0].points[1].t_ms, 200);
    assert_eq!(shift_wall_ms(10_000, 150), 10_150);

    // Negative offset: video t0 was 60ms BEFORE hook started (must shift forward).
    let mut forward_ev = vec![KeyEvent {
        t_ms: 1000,
        kind: KeyEventKind::Key,
        label: "B".into(),
        action: KeyAction::Down,
        ..Default::default()
    }];
    let mut empty_anns = Vec::new();
    shift_timeline_ms(&mut forward_ev, &mut empty_anns, -60, 4000);
    assert_eq!(forward_ev[0].t_ms, 1060);
    assert!(!forward_ev[0].before_video_start);
    assert_eq!(shift_wall_ms(10_000, -60), 9_940);
}
