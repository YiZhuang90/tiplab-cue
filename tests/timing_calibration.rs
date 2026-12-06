#[cfg(windows)]
mod timing {
    use clipper_core::{
        config::{Preset, Settings},
        ffmpeg::{self, Capture},
        geometry::{Monitor, PhysicalRect},
        keylog::{load_keylog, KeyAction, KeyEventKind},
        ring::Ring,
    };
    use clipper_daemon::{
        native,
        recorder::{Job, STOP},
    };
    use std::{
        ffi::OsStr,
        mem::size_of,
        os::windows::ffi::OsStrExt,
        path::{Path, PathBuf},
        ptr,
        sync::{
            atomic::{AtomicU32, AtomicU8, Ordering},
            mpsc, Arc,
        },
        thread,
        time::Duration,
    };
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect,
            UpdateWindow, PAINTSTRUCT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{
                SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
                MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
                GetSystemMetrics, KillTimer, PostMessageW, RegisterClassW, SetForegroundWindow,
                SetTimer, ShowWindow, TranslateMessage, MSG, SM_CXSCREEN, SM_CXVIRTUALSCREEN,
                SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOW,
                WNDCLASSW, WM_CLOSE, WM_DESTROY, WM_LBUTTONDOWN, WM_PAINT, WM_TIMER,
                WS_EX_TOPMOST, WS_POPUP,
            },
        },
    };

    #[link(name = "user32")]
    extern "system" {
        fn SetProcessDpiAwarenessContext(value: isize) -> i32;
    }

    const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
    const WIN_X: i32 = 120;
    const WIN_Y: i32 = 120;
    const WIN_W: u32 = 400;
    const WIN_H: u32 = 300;
    const CLICK_LOCAL_X: i32 = 200;
    const CLICK_LOCAL_Y: i32 = 150;
    const FAR_SAMPLE_X: usize = 48;
    const FAR_SAMPLE_Y: usize = 48;

    static WINDOW_STAGE: AtomicU32 = AtomicU32::new(0);
    static TICKER_STEP: AtomicU32 = AtomicU32::new(0);

    fn wide(value: &str) -> Vec<u16> {
        OsStr::new(value).encode_wide().chain([0]).collect()
    }

    unsafe extern "system" fn target_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TIMER => {
                TICKER_STEP.fetch_add(1, Ordering::Relaxed);
                let ticker_rc = RECT {
                    left: 250,
                    top: 10,
                    right: 390,
                    bottom: 42,
                };
                InvalidateRect(hwnd, &ticker_rc, 0);
                UpdateWindow(hwnd);
                0
            }
            WM_LBUTTONDOWN => {
                WINDOW_STAGE.fetch_add(1, Ordering::AcqRel);
                InvalidateRect(hwnd, ptr::null(), 0);
                UpdateWindow(hwnd);
                0
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let stage = WINDOW_STAGE.load(Ordering::Acquire);
                // COLORREF is 0x00BBGGRR:
                // 0 => Red #E02020 (0x002020E0)
                // 1 => Blue #2060F0 (0x00F06020)
                // 2+ => White #F0F0F0 (0x00F0F0F0)
                let bg_color = match stage {
                    0 => 0x002020E0,
                    1 => 0x00F06020,
                    _ => 0x00F0F0F0,
                };
                let bg_brush = CreateSolidBrush(bg_color);
                let full_rc = RECT {
                    left: 0,
                    top: 0,
                    right: WIN_W as i32,
                    bottom: WIN_H as i32,
                };
                FillRect(dc, &full_rc, bg_brush);
                DeleteObject(bg_brush);

                // Dark ticker strip at top-right + moving yellow square for opening-frame freeze checks.
                let track_rc = RECT {
                    left: 256,
                    top: 14,
                    right: 384,
                    bottom: 38,
                };
                let track_brush = CreateSolidBrush(0x00181818);
                FillRect(dc, &track_rc, track_brush);
                DeleteObject(track_brush);

                let step = (TICKER_STEP.load(Ordering::Relaxed) * 6) % 108;
                let block_left = 260 + step as i32;
                let block_rc = RECT {
                    left: block_left,
                    top: 16,
                    right: block_left + 16,
                    bottom: 36,
                };
                let block_brush = CreateSolidBrush(0x0015CCFA);
                FillRect(dc, &block_rc, block_brush);
                DeleteObject(block_brush);

                EndPaint(hwnd, &ps);
                0
            }
            WM_CLOSE => {
                KillTimer(hwnd, 1);
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                windows_sys::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    struct TestTargetWindow {
        hwnd: usize,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl TestTargetWindow {
        fn spawn() -> Self {
            WINDOW_STAGE.store(0, Ordering::Release);
            TICKER_STEP.store(0, Ordering::Release);
            let (tx, rx) = mpsc::sync_channel::<usize>(1);
            let thread = thread::spawn(move || unsafe {
                let instance = GetModuleHandleW(ptr::null());
                let cls_name = wide("VisualCueTimingTargetWin");
                let class = WNDCLASSW {
                    lpfnWndProc: Some(target_wnd_proc),
                    hInstance: instance,
                    lpszClassName: cls_name.as_ptr(),
                    ..Default::default()
                };
                RegisterClassW(&class);
                let hwnd = CreateWindowExW(
                    WS_EX_TOPMOST,
                    cls_name.as_ptr(),
                    wide("TimingTarget").as_ptr(),
                    WS_POPUP,
                    WIN_X,
                    WIN_Y,
                    WIN_W as i32,
                    WIN_H as i32,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    instance,
                    ptr::null(),
                );
                assert!(!hwnd.is_null(), "failed to create test target window");
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
                UpdateWindow(hwnd);
                SetTimer(hwnd, 1, 33, None);
                let _ = tx.send(hwnd as usize);
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            });
            let hwnd = rx.recv().expect("window handle");
            thread::sleep(Duration::from_millis(150));
            Self {
                hwnd,
                thread: Some(thread),
            }
        }

        fn reset(&self) {
            WINDOW_STAGE.store(0, Ordering::Release);
            unsafe {
                InvalidateRect(self.hwnd as HWND, ptr::null(), 0);
                UpdateWindow(self.hwnd as HWND);
                SetForegroundWindow(self.hwnd as HWND);
            }
            thread::sleep(Duration::from_millis(80));
        }
    }

    impl Drop for TestTargetWindow {
        fn drop(&mut self) {
            unsafe {
                PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
            }
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    fn move_cursor(screen_x: i32, screen_y: i32) {
        unsafe {
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
            let nx = ((i64::from(screen_x - vx) * 65535) / i64::from(vw)).clamp(0, 65535) as i32;
            let ny = ((i64::from(screen_y - vy) * 65535) / i64::from(vh)).clamp(0, 65535) as i32;
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: nx,
                        dy: ny,
                        mouseData: 0,
                        dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            SendInput(1, &input, size_of::<INPUT>() as i32);
        }
    }

    fn send_left_click(screen_x: i32, screen_y: i32) {
        move_cursor(screen_x, screen_y);
        thread::sleep(Duration::from_millis(5));
        unsafe {
            let inputs = [
                INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx: 0,
                            dy: 0,
                            mouseData: 0,
                            dwFlags: MOUSEEVENTF_LEFTDOWN,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
                INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx: 0,
                            dy: 0,
                            mouseData: 0,
                            dwFlags: MOUSEEVENTF_LEFTUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
            ];
            SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
        }
    }

    fn resolve_ffprobe(ffmpeg_exe: &Path) -> PathBuf {
        let sibling = ffmpeg_exe.with_file_name("ffprobe.exe");
        if sibling.is_file() {
            sibling
        } else {
            PathBuf::from("ffprobe.exe")
        }
    }

    fn probe_pts_ms(ffprobe: &Path, mp4: &Path) -> Vec<f64> {
        let out = ffmpeg::command(ffprobe)
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "frame=pts_time",
                "-of",
                "csv=p=0",
            ])
            .arg(mp4)
            .output()
            .expect("run ffprobe");
        assert!(
            out.status.success(),
            "ffprobe failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|line| line.trim().trim_end_matches(',').parse::<f64>().ok())
            .map(|sec| sec * 1000.0)
            .collect()
    }

    fn probe_stream_durations_ms(ffprobe: &Path, mp4: &Path) -> (Option<f64>, Option<f64>) {
        let out = ffmpeg::command(ffprobe)
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,duration",
                "-of",
                "csv=p=0",
            ])
            .arg(mp4)
            .output()
            .expect("probe stream durations");
        if !out.status.success() {
            return (None, None);
        }
        let mut video_ms = None;
        let mut audio_ms = None;
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let mut parts = line.trim().split(',');
            if let (Some(kind), Some(dur)) = (parts.next(), parts.next()) {
                if let Ok(sec) = dur.trim().parse::<f64>() {
                    match kind.trim() {
                        "video" => video_ms = Some(sec * 1000.0),
                        "audio" => audio_ms = Some(sec * 1000.0),
                        _ => {}
                    }
                }
            }
        }
        (video_ms, audio_ms)
    }

    fn decode_rgb_frames(ffmpeg_exe: &Path, mp4: &Path, width: usize, height: usize) -> Vec<Vec<u8>> {
        let out = ffmpeg::command(ffmpeg_exe)
            .args(["-v", "error", "-i"])
            .arg(mp4)
            .args(["-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
            .output()
            .expect("decode mp4 frames");
        assert!(
            out.status.success(),
            "ffmpeg decode failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stride = width * height * 3;
        assert!(stride > 0 && out.stdout.len() % stride == 0);
        out.stdout.chunks_exact(stride).map(ToOwned::to_owned).collect()
    }

    fn sample_patch(frame: &[u8], w: usize, cx: usize, cy: usize) -> (i32, i32, i32) {
        let mut r_sum = 0i32;
        let mut g_sum = 0i32;
        let mut b_sum = 0i32;
        let mut count = 0i32;
        for dy in -2..=2 {
            for dx in -2..=2 {
                let x = (cx as isize + dx) as usize;
                let y = (cy as isize + dy) as usize;
                let idx = (y * w + x) * 3;
                r_sum += i32::from(frame[idx]);
                g_sum += i32::from(frame[idx + 1]);
                b_sum += i32::from(frame[idx + 2]);
                count += 1;
            }
        }
        (r_sum / count, g_sum / count, b_sum / count)
    }

    fn has_emerald_ripple(
        frame: &[u8],
        w: usize,
        cx: i32,
        cy: i32,
        bg: (i32, i32, i32),
    ) -> bool {
        let mut hits = 0usize;
        for y in (cy - 36)..=(cy + 36) {
            for x in (cx - 36)..=(cx - 6) {
                let dx = x - cx;
                let dy = y - cy;
                let d2 = dx * dx + dy * dy;
                // Annulus radius 10..36px strictly left of cursor (covers Stage 1..3 ripples without YUV cursor-edge ringing)
                if !(100..=1296).contains(&d2) {
                    continue;
                }
                let idx = (y as usize * w + x as usize) * 3;
                let r = i32::from(frame[idx]);
                let g = i32::from(frame[idx + 1]);
                let b = i32::from(frame[idx + 2]);
                if (g - r >= 35 && g - b >= 20)
                    || (bg.2 > 180
                        && g - bg.1 >= 40
                        && (g - r) - (bg.1 - bg.0) >= 20
                        && b < bg.2 - 15)
                {
                    hits += 1;
                }
            }
        }
        hits >= 8
    }

    fn ticker_changed(f0: &[u8], fk: &[u8], w: usize) -> bool {
        let mut diff_sum = 0u64;
        let mut pixels = 0u64;
        for y in 16..36 {
            for x in 258..382 {
                let idx = (y * w + x) * 3;
                diff_sum += u64::from(f0[idx].abs_diff(fk[idx]))
                    + u64::from(f0[idx + 1].abs_diff(fk[idx + 1]))
                    + u64::from(f0[idx + 2].abs_diff(fk[idx + 2]));
                pixels += 3;
            }
        }
        (diff_sum as f64 / pixels as f64) >= 4.0
    }

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("vc-timing-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn run_case(
        label: &str,
        target: &TestTargetWindow,
        exe: &Path,
        ffprobe: &Path,
        monitor: &Monitor,
        capture: Capture,
        mic: Option<String>,
        fps: u8,
        click1_at_ms: u64,
        click2_at_ms: u64,
        stop_at_ms: u64,
    ) {
        target.reset();
        let click_sx = WIN_X + CLICK_LOCAL_X;
        let click_sy = WIN_Y + CLICK_LOCAL_Y;
        move_cursor(click_sx, click_sy);

        let tmp = TempDir::new();
        let ring = Ring::open(tmp.0.join("ring")).unwrap();
        let rect = PhysicalRect {
            x: WIN_X,
            y: WIN_Y,
            rel_x: WIN_X as u32,
            rel_y: WIN_Y as u32,
            width: WIN_W,
            height: WIN_H,
        };
        let mut settings = Settings::default();
        settings.preset = Preset::Custom;
        settings.custom.width = WIN_W;
        settings.custom.height = WIN_H;
        settings.custom.scale_percent = 100;
        settings.custom.fps = fps;
        settings.custom.max_bitrate_kbps = None;
        settings.custom.crf = 23;
        settings.mic_enabled = mic.is_some();
        settings.mic_device = mic.clone();
        settings.keylog_enabled = true;
        settings.mouselog_enabled = true;

        let signal = Arc::new(AtomicU8::new(0));
        let ring_pub = ring.clone();
        let job = Job {
            exe: exe.to_path_buf(),
            capture,
            monitor: monitor.clone(),
            rect,
            settings,
            microphone: mic,
            ring,
            signal: Arc::clone(&signal),
        };

        let driver = thread::spawn(move || {
            thread::sleep(Duration::from_millis(click1_at_ms));
            send_left_click(click_sx, click_sy);
            thread::sleep(Duration::from_millis(click2_at_ms - click1_at_ms));
            send_left_click(click_sx, click_sy);
            thread::sleep(Duration::from_millis(stop_at_ms - click2_at_ms));
            signal.store(STOP, Ordering::Release);
        });

        let clip = job
            .run(|_| {}, |_| {}, |_| {}, |_| {})
            .expect("recorder Job::run")
            .expect("Clip output");
        driver.join().unwrap();
        ring_pub.publish(&clip).expect("publish clip");

        let pts_ms = probe_pts_ms(ffprobe, &clip.mp4_path);
        let (video_dur_ms, audio_dur_ms) = probe_stream_durations_ms(ffprobe, &clip.mp4_path);
        let frames = decode_rgb_frames(exe, &clip.mp4_path, clip.width as usize, clip.height as usize);
        let n = pts_ms.len().min(frames.len());
        assert!(n >= 2, "{label}: too few decoded frames ({n})");

        let events_path = clip.mp4_path.with_extension("events.json");
        let log = load_keylog(&events_path).expect("events.json");
        let clicks: Vec<u64> = log
            .events
            .iter()
            .filter(|e| e.kind == KeyEventKind::MouseClick && e.action == KeyAction::Down)
            .map(|e| e.t_ms)
            .collect();

        let w = clip.width as usize;
        let mut flip1_idx = None;
        let mut flip2_idx = None;
        for (i, frame) in frames[..n].iter().enumerate() {
            let (r, _g, b) = sample_patch(frame, w, FAR_SAMPLE_X, FAR_SAMPLE_Y);
            if flip1_idx.is_none() && b > r + 80 && b > 150 {
                flip1_idx = Some(i);
            } else if flip1_idx.is_some() && flip2_idx.is_none() && r > 180 && b > 180 {
                flip2_idx = Some(i);
            }
        }

        let ripple1_idx = (0..n).find(|&i| {
            let bg = sample_patch(&frames[i], w, FAR_SAMPLE_X, FAR_SAMPLE_Y);
            has_emerald_ripple(&frames[i], w, CLICK_LOCAL_X, CLICK_LOCAL_Y, bg)
        });
        let ripple2_idx = (0..n).find(|&i| {
            let past_r1 = ripple1_idx.is_none_or(|r1| pts_ms[i] >= pts_ms[r1] + 650.0);
            let near_f2 = flip2_idx.is_some_and(|f2| i >= f2.saturating_sub(fps as usize));
            if !(past_r1 && (ripple1_idx.is_some() || near_f2)) {
                return false;
            }
            let bg = sample_patch(&frames[i], w, FAR_SAMPLE_X, FAR_SAMPLE_Y);
            has_emerald_ripple(&frames[i], w, CLICK_LOCAL_X, CLICK_LOCAL_Y, bg)
        });

        let ticker_move_idx = (1..n).find(|&i| ticker_changed(&frames[0], &frames[i], w));
        let static_open_ms = ticker_move_idx.map_or(-1.0, |i| pts_ms[i] - pts_ms[0]);

        let fmt = |idx: Option<usize>| -> String {
            idx.map_or_else(|| "NONE".into(), |i| format!("{:.0}ms (f#{i})", pts_ms[i]))
        };
        let delta = |a: Option<f64>, b: Option<usize>| -> String {
            match (a, b) {
                (Some(ev), Some(bi)) => format!("{:+.0}ms", ev - pts_ms[bi]),
                _ => "N/A".into(),
            }
        };
        let rdelta = |ri: Option<usize>, fi: Option<usize>| -> String {
            match (ri, fi) {
                (Some(r), Some(f)) => format!("{:+.0}ms", pts_ms[r] - pts_ms[f]),
                _ => "N/A".into(),
            }
        };
        let dur_str = match (video_dur_ms, audio_dur_ms) {
            (Some(v), Some(a)) => format!("vdur={v:.0}ms adur={a:.0}ms diff={:+.0}ms", v - a),
            (Some(v), None) => format!("vdur={v:.0}ms adur=none"),
            _ => "vdur=N/A".into(),
        };

        println!(
            "| {label} | {fps}fps | frames={n}, first_pts={:.1}ms, static_open={static_open_ms:.0}ms, {dur_str} | flip1={} | event1={:?} (ev-flip={}) | ripple1={} (rip-flip={}) | flip2={} | event2={:?} (ev-flip={}) | ripple2={} (rip-flip={}) |",
            pts_ms[0],
            fmt(flip1_idx),
            clicks.first(),
            delta(clicks.first().map(|v| *v as f64), flip1_idx),
            fmt(ripple1_idx),
            rdelta(ripple1_idx, flip1_idx),
            fmt(flip2_idx),
            clicks.get(1),
            delta(clicks.get(1).map(|v| *v as f64), flip2_idx),
            fmt(ripple2_idx),
            rdelta(ripple2_idx, flip2_idx),
        );
    }

    #[test]
    #[ignore]
    fn measure_real_recorder_timing_matrix() {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let exe = ffmpeg::resolve().expect("FFmpeg available");
        let ffprobe = resolve_ffprobe(&exe);
        let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN) as u32, GetSystemMetrics(SM_CYSCREEN) as u32) };
        let monitor = Monitor {
            id: "\\\\.\\DISPLAY1:0:0".into(),
            x: 0,
            y: 0,
            width: sw,
            height: sh,
            scale_factor: 1.0,
        };
        let dda_capture = native::capture(&monitor, &exe, 0).expect("detect capture");
        let mics = native::devices(&exe).unwrap_or_default();
        let mic_id = mics.first().map(|d| d.id.clone());
        println!("Detected capture={dda_capture:?}, screen={sw}x{sh}, mic={:?}", mics.first().map(|m| &m.name));

        let target = TestTargetWindow::spawn();

        run_case("dda_no_mic_15fps", &target, &exe, &ffprobe, &monitor, dda_capture.clone(), None, 15, 1400, 2900, 4200);
        run_case("dda_no_mic_30fps", &target, &exe, &ffprobe, &monitor, dda_capture.clone(), None, 30, 1400, 2900, 4200);
        if let Some(mic) = mic_id.clone() {
            run_case("dda_with_mic_15fps", &target, &exe, &ffprobe, &monitor, dda_capture.clone(), Some(mic.clone()), 15, 2200, 3700, 5000);
            run_case("dda_with_mic_30fps", &target, &exe, &ffprobe, &monitor, dda_capture.clone(), Some(mic), 30, 2200, 3700, 5000);
        } else {
            println!("SKIPPED mic cases: no DirectShow microphone detected");
        }
        run_case("dda_no_mic_2fps", &target, &exe, &ffprobe, &monitor, dda_capture, None, 2, 1400, 3200, 5200);
        run_case(
            "dda_fail_gdi_fallback_15fps",
            &target,
            &exe,
            &ffprobe,
            &monitor,
            Capture::Dda { adapter: 99, output: 99 },
            None,
            15,
            1400,
            2900,
            4200,
        );
    }

    #[test]
    #[ignore]
    fn analyze_latest_ring_clip_audio_vs_key_sync() {
        let exe = ffmpeg::resolve().expect("FFmpeg available");
        let ffprobe = resolve_ffprobe(&exe);
        let ring_dir = clipper_core::ring::ring_path().expect("ring path");
        let mut clips: Vec<_> = std::fs::read_dir(&ring_dir)
            .expect("read ring dir")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "mp4"))
            .filter_map(|p| {
                let m = std::fs::metadata(&p).ok()?.modified().ok()?;
                Some((m, p))
            })
            .collect();
        clips.sort_by_key(|(m, _)| std::cmp::Reverse(*m));
        let mp4 = clips
            .into_iter()
            .find(|(_, p)| p.with_extension("events.json").is_file())
            .expect("need an mp4 with companion events.json in ring cache")
            .1;
        let events_path = mp4.with_extension("events.json");
        let log = load_keylog(&events_path).expect("load events.json");
        let (video_dur_ms, audio_dur_ms) = probe_stream_durations_ms(&ffprobe, &mp4);

        let pcm_out = ffmpeg::command(&exe)
            .args(["-v", "error", "-i"])
            .arg(&mp4)
            .args(["-vn", "-ac", "1", "-ar", "16000", "-f", "s16le", "-"])
            .output()
            .expect("extract pcm audio");
        assert!(
            pcm_out.status.success() && pcm_out.stdout.len() >= 320,
            "latest clip must have audio stream: {}",
            String::from_utf8_lossy(&pcm_out.stderr)
        );
        let samples: Vec<f64> = pcm_out
            .stdout
            .chunks_exact(2)
            .map(|c| f64::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0)
            .collect();
        let win = 160usize; // 10ms buckets @ 16kHz
        let mut buckets: Vec<(u64, f64)> = samples
            .chunks(win)
            .enumerate()
            .map(|(idx, ch)| {
                let peak = ch.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
                ((idx as u64) * 10, peak)
            })
            .collect();
        let max_peak = buckets.iter().map(|(_, p)| *p).fold(0.0_f64, f64::max);
        let median_peak = if buckets.is_empty() {
            0.0
        } else {
            let mut sorted_peaks: Vec<f64> = buckets.iter().map(|(_, p)| *p).collect();
            sorted_peaks.sort_by(f64::total_cmp);
            sorted_peaks[sorted_peaks.len() / 2]
        };
        let thresh = (median_peak * 4.0).max(max_peak * 0.25).max(0.01);
        buckets.sort_by(|a, b| b.1.total_cmp(&a.1));

        let keys: Vec<(u64, String)> = log
            .events
            .iter()
            .filter(|e| e.action == KeyAction::Down && e.kind == KeyEventKind::Key)
            .map(|e| (e.t_ms, e.label.clone()))
            .collect();
        println!("Clip: {}", mp4.display());
        match (video_dur_ms, audio_dur_ms) {
            (Some(v), Some(a)) => {
                println!("Stream durations: vdur={v:.0}ms adur={a:.0}ms diff={:+.0}ms", v - a);
            }
            (Some(v), None) => println!("Stream durations: vdur={v:.0}ms adur=none"),
            _ => println!("Stream durations: N/A"),
        }
        println!(
            "Audio amplitude (10ms buckets): max_peak={max_peak:.5}, median_peak={median_peak:.5}, adaptive_thresh={thresh:.5}"
        );
        if max_peak < 0.01 {
            println!("NOTE: Audio track is near-silent (max_peak < 0.01); likely hardware noise suppression (e.g. Intel Smart Sound) gating percussive keyboard taps. Try saying a crisp syllable like \"1 / 2 / 3\" simultaneously with keypresses.");
        }
        println!("Key Down events (up to 10):");
        for (t, label) in keys.iter().take(10) {
            println!("  key {label} @ {t} ms");
        }
        println!("Top acoustic transient peaks (10ms buckets, adaptive_thresh >= {thresh:.5}):");
        let mut reported = Vec::<u64>::new();
        for (t_ms, peak) in buckets {
            if peak < thresh {
                break;
            }
            if reported.iter().any(|&p| p.abs_diff(t_ms) < 180) {
                continue;
            }
            reported.push(t_ms);
            let nearest = keys
                .iter()
                .min_by_key(|(kt, _)| kt.abs_diff(t_ms))
                .map(|(kt, lbl)| format!("{lbl}@{kt}ms (audio-key={:+}ms)", t_ms as i64 - *kt as i64));
            println!("  audio peak={peak:.3} @ {t_ms} ms -> nearest {:?}", nearest);
            if reported.len() >= 10 {
                break;
            }
        }
    }
}
