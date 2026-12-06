use clipper_core::{
    ffmpeg,
    keylog::{
        generate_annotations_ass, generate_banner_ass, Annotation, AnnotationBbox, AnnotationPoint,
        AnnotationTool, KeyAction, KeyEvent, KeyEventKind,
    },
};
use std::{ffi::OsString, fs, path::Path};

fn checked(ffmpeg: &Path, args: impl IntoIterator<Item = OsString>) -> Vec<u8> {
    let result = ffmpeg::command(ffmpeg)
        .args(args)
        .output()
        .expect("run FFmpeg");
    assert!(
        result.status.success(),
        "FFmpeg failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    result.stdout
}

fn options(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

fn atoms(mut bytes: &[u8]) -> Vec<[u8; 4]> {
    let mut atoms = Vec::new();
    while bytes.len() >= 8 {
        let length = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
        assert!(
            (8..=bytes.len()).contains(&length),
            "invalid MP4 top-level atom size"
        );
        atoms.push(bytes[4..8].try_into().unwrap());
        bytes = &bytes[length..];
    }
    assert!(bytes.is_empty());
    atoms
}

#[test]
fn live_ffmpeg_magenta_border_and_one_pixel_target_survive_remux_and_poster() {
    let exe = ffmpeg::resolve().expect("FFmpeg must be available for calibration");
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("calibration.rgb");
    let mkv = tmp.path().join("calibration.part.mkv");
    let mp4 = tmp.path().join("calibration.part.mp4");
    let poster = tmp.path().join("calibration.jpg");
    let mut frame = Vec::new();
    for y in 0..100 {
        for x in 0..132 {
            let pixel = match (x, y) {
                (64, 50) => [255, 255, 255],
                (1 | 130, _) | (_, 1 | 98) => [255, 0, 255],
                _ => [36, 36, 36],
            };
            frame.extend(pixel);
        }
    }
    fs::write(&input, frame.repeat(3)).unwrap();
    let mut record = options(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-progress",
        "pipe:1",
        "-f",
        "rawvideo",
        "-pixel_format",
        "rgb24",
        "-video_size",
        "132x100",
        "-framerate",
        "2",
        "-i",
    ]);
    record.push(input.into_os_string());
    record.extend(options(&[
        "-vf",
        "crop=128:96:2:2,format=yuv420p",
        "-fps_mode",
        "cfr",
        "-an",
        "-c:v",
        "libx264",
        "-preset",
        "slow",
        "-crf",
        "30",
        "-g",
        "20",
        "-bf",
        "2",
        "-threads",
        "2",
        "-x264-params",
        "rc-lookahead=4",
        "-f",
        "matroska",
    ]));
    record.push(mkv.as_os_str().into());
    let stdout = checked(&exe, record);
    let mut progress = ffmpeg::Progress::default();
    for line in String::from_utf8_lossy(&stdout).lines() {
        progress.parse_line(line);
    }
    assert_eq!(progress.frames, 3);
    assert!(progress.ended);
    checked(&exe, ffmpeg::remux_args(&mkv, &mp4));
    checked(&exe, ffmpeg::poster_args(&mp4, &poster));
    let order = atoms(&fs::read(&mp4).unwrap());
    let moov = order.iter().position(|atom| atom == b"moov").unwrap();
    let mdat = order.iter().position(|atom| atom == b"mdat").unwrap();
    assert!(moov < mdat, "moov must precede mdat for faststart");

    let mut decode = options(&["-hide_banner", "-loglevel", "error", "-i"]);
    decode.push(mp4.as_os_str().into());
    decode.extend(options(&[
        "-frames:v",
        "1",
        "-threads",
        "1",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "pipe:1",
    ]));
    let rgb = checked(&exe, decode);
    assert_eq!(rgb.len(), 128 * 96 * 3);
    assert!(
        !rgb.chunks_exact(3)
            .any(|pixel| pixel[0] > 90 && pixel[2] > 90 && pixel[1] < 65),
        "magenta leaked into the output"
    );
    let target = (48 * 128 + 62) * 3;
    assert!(
        rgb[target..target + 3].iter().all(|channel| *channel > 170),
        "the one-pixel target was lost"
    );
    assert!(
        rgb[target + 3..target + 6]
            .iter()
            .all(|channel| *channel < 80),
        "the target spread past one pixel"
    );
    let jpeg = fs::read(&poster).unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]) && jpeg.ends_with(&[0xff, 0xd9]));
    let mut decode = options(&["-hide_banner", "-loglevel", "error", "-i"]);
    decode.push(poster.into_os_string());
    decode.extend(options(&[
        "-frames:v",
        "1",
        "-threads",
        "1",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "pipe:1",
    ]));
    assert_eq!(checked(&exe, decode).len(), 320 * 240 * 3);
}

#[test]
fn live_ffmpeg_keylog_banner_extends_height_and_renders_subtitles() {
    let exe = ffmpeg::resolve().expect("FFmpeg must be available");
    let tmp = tempfile::tempdir().unwrap();
    let mkv = tmp.path().join("src.part.mkv");
    let ass = tmp.path().join("keys.ass");
    let mp4 = tmp.path().join("out.mp4");

    let mut src = options(&[
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=c=0x18181b:s=640x360:r=2:d=3",
        "-c:v",
        "libx264",
        "-crf",
        "30",
        "-f",
        "matroska",
    ]);
    src.push(mkv.as_os_str().into());
    checked(&exe, src);

    let events = vec![
        KeyEvent {
            t_ms: 150,
            kind: KeyEventKind::Key,
            label: "Shift".into(),
            modifiers: vec!["Shift".into()],
            action: KeyAction::Down,
            pressed_keys: vec!["Shift".into()],
            ..Default::default()
        },
        KeyEvent {
            t_ms: 800,
            kind: KeyEventKind::Key,
            label: "Shift".into(),
            action: KeyAction::Up,
            ..Default::default()
        },
        KeyEvent {
            t_ms: 1000,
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
            t_ms: 1400,
            kind: KeyEventKind::MouseClick,
            label: "LMB".into(),
            action: KeyAction::Up,
            ..Default::default()
        },
        KeyEvent {
            t_ms: 1700,
            kind: KeyEventKind::MouseWheel,
            label: "Ctrl+Wheel ↑".into(),
            modifiers: vec!["Ctrl".into()],
            action: KeyAction::Down,
            pressed_keys: vec!["Ctrl".into(), "Wheel ↑".into()],
            wheel_delta: Some(120),
            ..Default::default()
        },
        KeyEvent {
            t_ms: 2200,
            kind: KeyEventKind::Shortcut,
            label: "Ctrl+Shift+P".into(),
            modifiers: vec!["Ctrl".into(), "Shift".into()],
            action: KeyAction::Down,
            pressed_keys: vec!["Ctrl".into(), "Shift".into(), "P".into()],
            ..Default::default()
        },
        KeyEvent {
            t_ms: 2800,
            kind: KeyEventKind::Key,
            label: "P".into(),
            action: KeyAction::Up,
            ..Default::default()
        },
    ];
    let script = generate_banner_ass(&events, 640, 360, 3000, 10);
    fs::write(&ass, script).unwrap();
    checked(&exe, ffmpeg::render_keylog_banner_args(&mkv, &ass, 28, &mp4));

    let mut decode = options(&["-hide_banner", "-loglevel", "error", "-i"]);
    decode.push(mp4.as_os_str().into());
    decode.extend(options(&[
        "-frames:v",
        "1",
        "-threads",
        "1",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "pipe:1",
    ]));
    let rgb = checked(&exe, decode);
    assert_eq!(rgb.len(), 640 * (360 + ffmpeg::KEYLOG_BANNER_HEIGHT as usize) * 3);

    let ann_ass = tmp.path().join("ann.ass");
    let ann_mp4 = tmp.path().join("ann.mp4");
    let annotations = vec![
        Annotation {
            id: 1,
            tool: AnnotationTool::Laser,
            color: "#ef4444".into(),
            t_start_ms: 200,
            t_end_ms: 1450,
            points: vec![
                AnnotationPoint { t_ms: 200, x: 90, y: 120, x_norm: 0.14, y_norm: 0.28 },
                AnnotationPoint { t_ms: 320, x: 220, y: 180, x_norm: 0.34, y_norm: 0.41 },
            ],
            bbox: None,
            note: None,
            before_video_start: false,
            after_video_end: false,
        },
        Annotation {
            id: 2,
            tool: AnnotationTool::Rect,
            color: "#22c55e".into(),
            t_start_ms: 100,
            t_end_ms: 2500,
            points: vec![],
            bbox: Some(AnnotationBbox {
                x: 300, y: 90, width: 220, height: 140,
                x_norm: 0.47, y_norm: 0.21, w_norm: 0.34, h_norm: 0.32,
            }),
            note: None,
            before_video_start: false,
            after_video_end: false,
        },
        Annotation {
            id: 3,
            tool: AnnotationTool::Arrow,
            color: "#38bdf8".into(),
            t_start_ms: 100,
            t_end_ms: 2500,
            points: vec![
                AnnotationPoint { t_ms: 100, x: 140, y: 280, x_norm: 0.22, y_norm: 0.64 },
                AnnotationPoint { t_ms: 100, x: 295, y: 170, x_norm: 0.46, y_norm: 0.39 },
            ],
            bbox: None,
            note: None,
            before_video_start: false,
            after_video_end: false,
        },
    ];
    let ann_h = 360 + ffmpeg::KEYLOG_BANNER_HEIGHT;
    fs::write(&ann_ass, generate_annotations_ass(&annotations, 640, ann_h, 3000)).unwrap();
    checked(&exe, ffmpeg::render_annotations_args(&mp4, &ann_ass, 28, 10, &ann_mp4));
    let mut decode_ann = options(&["-hide_banner", "-loglevel", "error", "-i"]);
    decode_ann.push(ann_mp4.into_os_string());
    decode_ann.extend(options(&["-frames:v", "1", "-threads", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"]));
    assert_eq!(checked(&exe, decode_ann).len(), 640 * (ann_h as usize) * 3);
}
