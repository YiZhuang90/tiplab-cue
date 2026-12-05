use super::*;
use tauri::{Manager, PhysicalPosition, PhysicalSize};

pub fn capture(monitor: &Monitor, exe: &Path, monitor_index: usize) -> io::Result<Capture> {
    #[cfg(target_os = "linux")]
    {
        let _ = (monitor, exe, monitor_index);
        match ffmpeg::detect_display_session() {
            ffmpeg::DisplaySession::X11 { display } => Ok(Capture::X11 { display }),
            ffmpeg::DisplaySession::Wayland => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "当前会话是 Wayland。此版本需要 X11 才能录屏。",
            )),
            ffmpeg::DisplaySession::Unavailable => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "没有可用的 X11 显示器。",
            )),
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = monitor_index;
        let index = mac::display_index(monitor)?;
        let (screens, _) = super::avfoundation_devices(exe)?;
        let name = format!("Capture screen {index}");
        screens
            .into_iter()
            .find(|screen| screen.name == name)
            .and_then(|screen| screen.id.parse().ok())
            .map(|screen| Capture::AvFoundation { screen })
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "找不到当前显示器的录屏设备。"))
    }
}

pub fn prepare_child(command: &mut Command) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        let parent = std::process::id();
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(io::Error::other("recording parent exited"));
                }
                Ok(())
            });
        }
    }
    #[cfg(target_os = "macos")]
    let _ = command;
}

pub fn attach_child(_: &Child) -> io::Result<()> {
    Ok(())
}

pub fn flush_selection_hide() {}

pub fn show_borders(app: &tauri::AppHandle, bounds: &[Bounds]) -> Vec<usize> {
    bounds
        .iter()
        .enumerate()
        .filter_map(|(index, area)| {
            let window = tauri::window::WindowBuilder::new(app, format!("border-{index}"))
                .decorations(false)
                .shadow(false)
                .visible(false)
                .focused(false)
                .focusable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .background_color(tauri::window::Color(52, 211, 153, 255))
                .build()
                .ok()?;
            let placed = window
                .set_size(PhysicalSize::new(area.width, area.height))
                .and_then(|_| window.set_position(PhysicalPosition::new(area.x, area.y)))
                .and_then(|_| window.set_ignore_cursor_events(true))
                .and_then(|_| window.show());
            if placed.is_err() {
                let _ = window.destroy();
            }
            placed.ok().map(|_| index)
        })
        .collect()
}

pub fn hide_borders(app: &tauri::AppHandle, handles: Vec<usize>) {
    for handle in handles {
        if let Some(window) = app.get_window(&format!("border-{handle}")) {
            let _ = window.destroy();
        }
    }
}

pub fn show_hud(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    window.show()
}

#[cfg(target_os = "linux")]
pub fn previous_foreground() -> usize {
    0
}
#[cfg(target_os = "linux")]
pub fn restore_foreground(_: usize) {}

#[cfg(target_os = "linux")]
mod x11 {
    use super::*;
    use clipboard_rs::{Clipboard, ClipboardContext};
    use std::{
        path::PathBuf,
        sync::{Mutex, OnceLock},
    };

    struct OwnedClipboard {
        context: ClipboardContext,
        sequence: u64,
        path: PathBuf,
    }
    static OWNER: OnceLock<Mutex<Option<OwnedClipboard>>> = OnceLock::new();

    pub fn clipboard_copy_text(text: &str) -> io::Result<Option<u64>> {
        let mut owner = OWNER.get_or_init(|| Mutex::new(None)).lock().unwrap();
        let context =
            ClipboardContext::new().map_err(|error| io::Error::other(error.to_string()))?;
        context
            .set_text(text.to_owned())
            .map_err(|error| io::Error::other(error.to_string()))?;
        let sequence = clipper_core::now_ms();
        *owner = Some(OwnedClipboard {
            context,
            sequence,
            path: PathBuf::new(),
        });
        Ok(Some(sequence))
    }

    pub fn clipboard_copy_files(paths: &[PathBuf]) -> io::Result<Option<u64>> {
        let mut owner = OWNER.get_or_init(|| Mutex::new(None)).lock().unwrap();
        let context =
            ClipboardContext::new().map_err(|error| io::Error::other(error.to_string()))?;
        let strings: Vec<String> = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        context
            .set_files(strings)
            .map_err(|error| io::Error::other(error.to_string()))?;
        let sequence = clipper_core::now_ms();
        *owner = Some(OwnedClipboard {
            context,
            sequence,
            path: paths.first().cloned().unwrap_or_default(),
        });
        Ok(Some(sequence))
    }

    pub fn clipboard_copy(path: &Path, mode: CopyMode) -> io::Result<Option<u64>> {
        let mut owner = OWNER.get_or_init(|| Mutex::new(None)).lock().unwrap();
        let context =
            ClipboardContext::new().map_err(|error| io::Error::other(error.to_string()))?;
        let string = path.to_string_lossy().into_owned();
        match mode {
            CopyMode::File => context.set_files(vec![string]),
            CopyMode::PathText | CopyMode::Keystrokes => context.set_text(string),
        }
        .map_err(|error| io::Error::other(error.to_string()))?;
        let sequence = clipper_core::now_ms();
        *owner = Some(OwnedClipboard {
            context,
            sequence,
            path: path.into(),
        });
        Ok(Some(sequence))
    }

    pub fn clipboard_sequence() -> Option<u64> {
        let owner = OWNER.get()?.lock().ok()?;
        let owner = owner.as_ref()?;
        let files = owner.context.get_files().unwrap_or_default();
        let matches = files.iter().any(|file| Path::new(file) == owner.path)
            || owner
                .context
                .get_text()
                .is_ok_and(|text| Path::new(&text) == owner.path);
        matches.then_some(owner.sequence)
    }
}

#[cfg(target_os = "linux")]
pub use x11::{clipboard_copy, clipboard_copy_files, clipboard_copy_text, clipboard_sequence};

#[cfg(target_os = "macos")]
mod mac {
    use super::*;

    #[repr(C)]
    struct Point {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    struct Size {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    struct Rect {
        origin: Point,
        size: Size,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(display: u32) -> Rect;
    }

    pub fn display_index(monitor: &Monitor) -> io::Result<usize> {
        let mut ids = [0u32; 32];
        let mut count = 0;
        if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) } != 0 {
            return Err(io::Error::other("无法枚举当前显示器。"));
        }
        let scale = monitor.scale_factor;
        ids[..count as usize]
            .iter()
            .position(|id| {
                let bounds = unsafe { CGDisplayBounds(*id) };
                (bounds.origin.x * scale).round() as i32 == monitor.x
                    && (bounds.origin.y * scale).round() as i32 == monitor.y
                    && (bounds.size.width * scale).round() as u32 == monitor.width
                    && (bounds.size.height * scale).round() as u32 == monitor.height
            })
            .ok_or_else(|| io::Error::other("无法匹配当前显示器的物理坐标。"))
    }

    fn appkit(code: &str, args: &[&str]) -> io::Result<String> {
        let output = Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", code, "--"])
            .args(args)
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    pub fn previous_foreground() -> usize {
        appkit("ObjC.import('AppKit'); String($.NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier);", &[]).ok().and_then(|pid| pid.parse().ok()).unwrap_or_default()
    }

    pub fn restore_foreground(pid: usize) {
        if pid == 0 {
            return;
        }
        let _ = appkit("ObjC.import('AppKit'); function run(a) { $.NSRunningApplication.runningApplicationWithProcessIdentifier(Number(a[0])).activateWithOptions(2); }", &[&pid.to_string()]);
    }

    pub fn clipboard_sequence() -> Option<u64> {
        appkit(
            "ObjC.import('AppKit'); String($.NSPasteboard.generalPasteboard.changeCount);",
            &[],
        )
        .ok()?
        .parse()
        .ok()
    }

    pub fn clipboard_copy_text(text: &str) -> io::Result<Option<u64>> {
        let script = r#"ObjC.import('AppKit'); function run(a) {
          const pasteboard = $.NSPasteboard.generalPasteboard;
          pasteboard.clearContents;
          const ok = pasteboard.setStringForType($(a[0]), $.NSPasteboardTypeString);
          if (!ok) throw Error('Clipboard copy failed');
          return String(pasteboard.changeCount);
        }"#;
        Ok(appkit(script, &[text])?.parse().ok())
    }

    pub fn clipboard_copy_files(paths: &[PathBuf]) -> io::Result<Option<u64>> {
        let Some(first) = paths.first() else {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "no files"));
        };
        clipboard_copy(first, CopyMode::File)
    }

    pub fn clipboard_copy(path: &Path, mode: CopyMode) -> io::Result<Option<u64>> {
        let script = r#"ObjC.import('AppKit'); function run(a) {
          const pasteboard = $.NSPasteboard.generalPasteboard;
          pasteboard.clearContents;
          const ok = a[0] === 'file'
            ? pasteboard.writeObjects($.NSArray.arrayWithObject($.NSURL.fileURLWithPath($(a[1]))))
            : pasteboard.setStringForType($(a[1]), $.NSPasteboardTypeString);
          if (!ok) throw Error('Clipboard copy failed');
          return String(pasteboard.changeCount);
        }"#;
        let mode = if mode == CopyMode::File {
            "file"
        } else {
            "path"
        };
        Ok(appkit(script, &[mode, &path.to_string_lossy()])?
            .parse()
            .ok())
    }
}

#[cfg(target_os = "macos")]
pub use mac::{
    clipboard_copy, clipboard_copy_files, clipboard_copy_text, clipboard_sequence,
    previous_foreground, restore_foreground,
};

pub struct KeystrokeRecorder;

impl KeystrokeRecorder {
    pub fn start(
        _config: super::InputCaptureConfig,
        _on_keys: impl Fn(Vec<String>) + Send + 'static,
        _on_laser: impl Fn(bool) + Send + 'static,
    ) -> io::Result<Self> {
        Ok(Self)
    }

    pub fn finish(self) -> super::CaptureResult {
        super::CaptureResult::default()
    }
}
