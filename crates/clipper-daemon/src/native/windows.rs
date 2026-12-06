use super::*;
use std::{
    ffi::OsStr,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    ptr, thread,
    time::Duration,
};
use windows::Win32::Graphics::Dxgi::{
    Common::DXGI_MODE_ROTATION_IDENTITY, CreateDXGIFactory1, IDXGIFactory1,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GlobalFree, HANDLE, HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, PAINTSTRUCT},
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
            RegisterClipboardFormatW, SetClipboardData,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        LibraryLoader::GetModuleHandleW,
        Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
    },
    UI::WindowsAndMessaging::*,
};

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

pub fn capture(monitor: &Monitor, _: &Path, _: usize) -> io::Result<Capture> {
    let capture = unsafe {
        let factory: windows::core::Result<IDXGIFactory1> = CreateDXGIFactory1();
        let mut result = None;
        if let Ok(factory) = factory {
            'adapters: for adapter_index in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(adapter_index) else {
                    break;
                };
                for output_index in 0.. {
                    let Ok(output) = adapter.EnumOutputs(output_index) else {
                        break;
                    };
                    let Ok(desc) = output.GetDesc() else { continue };
                    let area = desc.DesktopCoordinates;
                    if desc.AttachedToDesktop.as_bool()
                        && (
                            area.left,
                            area.top,
                            area.right - area.left,
                            area.bottom - area.top,
                        ) == (
                            monitor.x,
                            monitor.y,
                            monitor.width as i32,
                            monitor.height as i32,
                        )
                    {
                        result = (desc.Rotation == DXGI_MODE_ROTATION_IDENTITY).then_some(
                            Capture::Dda {
                                adapter: adapter_index,
                                output: output_index,
                            },
                        );
                        break 'adapters;
                    }
                }
            }
        }
        result
    };
    Ok(capture.unwrap_or(Capture::Gdi))
}

pub fn prepare_child(_: &mut Command) {}

pub struct ChildGuard(HANDLE);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub fn attach_child(child: &Child) -> io::Result<ChildGuard> {
    unsafe {
        let handle = CreateJobObjectW(ptr::null(), ptr::null());
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let guard = ChildGuard(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
            || AssignProcessToJobObject(handle, child.as_raw_handle()) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(guard)
    }
}

pub fn previous_foreground() -> usize {
    unsafe { GetForegroundWindow() as usize }
}

pub fn restore_foreground(window: usize) {
    if window != 0 {
        unsafe {
            SetForegroundWindow(window as HWND);
        }
    }
}

pub fn flush_selection_hide() {
    unsafe {
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
    }
}

unsafe extern "system" fn border_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            let green = CreateSolidBrush(0x0099d334);
            FillRect(dc, &paint.rcPaint, green);
            DeleteObject(green);
            EndPaint(hwnd, &paint);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

pub fn show_borders(_: &tauri::AppHandle, bounds: &[Bounds]) -> Vec<usize> {
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let name = wide(OsStr::new("LlmClipperBorder"));
        let class = WNDCLASSW {
            lpfnWndProc: Some(border_proc),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&class);
        bounds
            .iter()
            .filter_map(|area| {
                let window = CreateWindowExW(
                    WS_EX_TRANSPARENT
                        | WS_EX_LAYERED
                        | WS_EX_NOACTIVATE
                        | WS_EX_TOOLWINDOW
                        | WS_EX_TOPMOST,
                    name.as_ptr(),
                    ptr::null(),
                    WS_POPUP,
                    area.x,
                    area.y,
                    area.width as i32,
                    area.height as i32,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    instance,
                    ptr::null(),
                );
                if window.is_null() {
                    return None;
                }
                SetLayeredWindowAttributes(window, 0, 255, LWA_ALPHA);
                SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE);
                ShowWindow(window, SW_SHOWNOACTIVATE);
                Some(window as usize)
            })
            .collect()
    }
}

pub fn hide_borders(_: &tauri::AppHandle, handles: Vec<usize>) {
    for handle in handles {
        unsafe {
            DestroyWindow(handle as HWND);
        }
    }
}

pub fn show_hud(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    let hwnd = window.hwnd()?.0.cast();
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            (style | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize) & !(WS_EX_APPWINDOW as isize),
        );
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    Ok(())
}

pub fn clipboard_sequence() -> Option<u64> {
    let sequence = unsafe { GetClipboardSequenceNumber() };
    (sequence != 0).then_some(u64::from(sequence))
}

fn clipboard_data(format: u32, contents: &[u8]) -> io::Result<()> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, contents.len());
        if memory.is_null() {
            return Err(io::Error::last_os_error());
        }
        let data = GlobalLock(memory);
        if data.is_null() {
            let error = io::Error::last_os_error();
            GlobalFree(memory);
            return Err(error);
        }
        ptr::copy_nonoverlapping(contents.as_ptr(), data.cast::<u8>(), contents.len());
        GlobalUnlock(memory);
        if SetClipboardData(format, memory).is_null() {
            let error = io::Error::last_os_error();
            GlobalFree(memory);
            return Err(error);
        }
        Ok(())
    }
}

pub fn clipboard_copy_text(text: &str) -> io::Result<Option<u64>> {
    struct Clipboard(HWND);
    impl Drop for Clipboard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
                DestroyWindow(self.0);
            }
        }
    }

    let class = wide(OsStr::new("STATIC"));
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
        )
    };
    if window.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mut opened = false;
    for attempt in 0..8 {
        if unsafe { OpenClipboard(window) } != 0 {
            opened = true;
            break;
        }
        if attempt < 7 {
            thread::sleep(Duration::from_millis(5u64 << attempt));
        }
    }
    if !opened {
        let error = io::Error::last_os_error();
        unsafe {
            DestroyWindow(window);
        }
        return Err(error);
    }
    let clipboard = Clipboard(window);
    if unsafe { EmptyClipboard() } == 0 {
        return Err(io::Error::last_os_error());
    }
    let encoded: Vec<_> = OsStr::new(text)
        .encode_wide()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    clipboard_data(13, &encoded)?; // CF_UNICODETEXT
    drop(clipboard);
    Ok(clipboard_sequence())
}

pub fn clipboard_copy_files(paths: &[PathBuf]) -> io::Result<Option<u64>> {
    if paths.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "没有可复制的文件。",
        ));
    }
    struct Clipboard(HWND);
    impl Drop for Clipboard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
                DestroyWindow(self.0);
            }
        }
    }

    let class = wide(OsStr::new("STATIC"));
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
        )
    };
    if window.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mut opened = false;
    for attempt in 0..8 {
        if unsafe { OpenClipboard(window) } != 0 {
            opened = true;
            break;
        }
        if attempt < 7 {
            thread::sleep(Duration::from_millis(5u64 << attempt));
        }
    }
    if !opened {
        let error = io::Error::last_os_error();
        unsafe {
            DestroyWindow(window);
        }
        return Err(error);
    }
    let clipboard = Clipboard(window);
    if unsafe { EmptyClipboard() } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut files = Vec::from(20u32.to_le_bytes()); // DROPFILES.pFiles
    files.extend([0; 12]);
    files.extend(1u32.to_le_bytes()); // DROPFILES.fWide
    for path in paths {
        let text: Vec<_> = wide(path.as_os_str())
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        files.extend(text);
    }
    files.extend([0, 0]);
    clipboard_data(15, &files)?; // CF_HDROP
    let effect = wide(OsStr::new("Preferred DropEffect"));
    let format = unsafe { RegisterClipboardFormatW(effect.as_ptr()) };
    if format != 0 {
        clipboard_data(format, &1u32.to_le_bytes())?;
    }
    drop(clipboard);
    Ok(clipboard_sequence())
}

pub fn clipboard_copy(path: &Path, mode: CopyMode) -> io::Result<Option<u64>> {
    if mode == CopyMode::PathText {
        return clipboard_copy_text(&path.to_string_lossy());
    }
    clipboard_copy_files(&[path.to_path_buf()])
}

mod keyhook {
    use super::{wide, CaptureResult, InputCaptureConfig};
    use clipper_core::{
        geometry::PhysicalRect,
        keylog::{
            Annotation, AnnotationPoint, AnnotationTool, KeyAction, KeyEvent, KeyEventKind,
        },
    };
    use std::{
        cell::RefCell,
        ffi::OsStr,
        io, ptr,
        sync::{mpsc, Mutex, OnceLock},
        thread::{self, JoinHandle},
        time::Instant,
    };
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM},
        Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject,
            AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
            DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::GetCurrentThreadId,
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
                KEYEVENTF_KEYUP, VK_APPS, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN,
                VK_END, VK_ESCAPE, VK_F1, VK_F24, VK_HOME, VK_INSERT, VK_LBUTTON, VK_LCONTROL,
                VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MBUTTON, VK_MENU, VK_NEXT, VK_NUMLOCK,
                VK_PAUSE, VK_PRIOR, VK_RBUTTON, VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU,
                VK_RSHIFT, VK_RWIN, VK_SCROLL, VK_SHIFT, VK_SNAPSHOT, VK_SPACE, VK_TAB, VK_UP,
            },
            WindowsAndMessaging::{
                CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                GetCursorPos, GetMessageW, KillTimer, PostThreadMessageW, RegisterClassW, SetTimer,
                SetWindowDisplayAffinity, SetWindowsHookExW, ShowWindow, TranslateMessage,
                UnhookWindowsHookEx, UpdateLayeredWindow, HHOOK, KBDLLHOOKSTRUCT, MSG,
                MSLLHOOKSTRUCT, SW_SHOWNOACTIVATE, ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE,
                WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
                WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT,
                WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASSW,
                WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
                WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    };

    const LASER_COLOR: &str = "#ef4444";
    const LASER_LIFETIME_MS: u64 = 1250;
    const LASER_HOLD_MIN_MS: u64 = 180;
    const LASER_TIMER_ID: usize = 1;
    const MASK_VK: u16 = 0xE8;

    struct ActiveHook {
        started: Instant,
        started_wall_ms: u64,
        capture_keyboard: bool,
        capture_mouse: bool,
        live_laser: bool,
        ignore_combo: Option<(bool, bool, bool, bool, String)>,
        rect: PhysicalRect,
        video_width: u32,
        video_height: u32,
        held_vks: Vec<u16>,
        held_mouse: Vec<&'static str>,
        events: Vec<KeyEvent>,
        live_tx: mpsc::SyncSender<Vec<String>>,
        laser_tx: mpsc::SyncSender<bool>,
        alt_held: bool,
        alt_other_key: bool,
        alt_started_at: Option<Instant>,
        alt_laser_used: bool,
        active_stroke: Option<Annotation>,
        completed_annotations: Vec<Annotation>,
    }

    struct LaserSeg {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        created: Instant,
    }

    struct LiveLaserCanvas {
        cursor: Option<(f32, f32)>,
        last_pt: Option<(f32, f32, Instant)>,
        segments: Vec<LaserSeg>,
        scale: f64,
        had_content: bool,
    }

    struct LaserOverlaySurface {
        hwnd: HWND,
        mem_dc: HDC,
        dib: HBITMAP,
        old_obj: HGDIOBJ,
        bits: *mut u8,
        width: u32,
        height: u32,
        rect: PhysicalRect,
    }

    impl Drop for LaserOverlaySurface {
        fn drop(&mut self) {
            unsafe {
                KillTimer(self.hwnd, LASER_TIMER_ID);
                if !self.mem_dc.is_null() {
                    if !self.old_obj.is_null() {
                        SelectObject(self.mem_dc, self.old_obj);
                    }
                    if !self.dib.is_null() {
                        DeleteObject(self.dib);
                    }
                    DeleteDC(self.mem_dc);
                }
                if !self.hwnd.is_null() {
                    DestroyWindow(self.hwnd);
                }
            }
        }
    }

    static ACTIVE: OnceLock<Mutex<Option<ActiveHook>>> = OnceLock::new();
    static LASER_CANVAS: OnceLock<Mutex<Option<LiveLaserCanvas>>> = OnceLock::new();

    thread_local! {
        static SURFACE: RefCell<Option<LaserOverlaySurface>> = const { RefCell::new(None) };
    }

    fn active_cell() -> &'static Mutex<Option<ActiveHook>> {
        ACTIVE.get_or_init(|| Mutex::new(None))
    }

    fn laser_cell() -> &'static Mutex<Option<LiveLaserCanvas>> {
        LASER_CANVAS.get_or_init(|| Mutex::new(None))
    }

    fn blend_pixel(buf: &mut [u8], idx: usize, sr: f32, sg: f32, sb: f32, sa: f32) {
        if sa <= 0.001 {
            return;
        }
        let inv = 1.0 - sa;
        let db = f32::from(buf[idx]);
        let dg = f32::from(buf[idx + 1]);
        let dr = f32::from(buf[idx + 2]);
        let da = f32::from(buf[idx + 3]);
        let out_a = (sa * 255.0 + da * inv).clamp(0.0, 255.0);
        let out_b = (sb * sa + db * inv).min(out_a);
        let out_g = (sg * sa + dg * inv).min(out_a);
        let out_r = (sr * sa + dr * inv).min(out_a);
        buf[idx] = out_b.round() as u8;
        buf[idx + 1] = out_g.round() as u8;
        buf[idx + 2] = out_r.round() as u8;
        buf[idx + 3] = out_a.round() as u8;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_capsule(
        buf: &mut [u8],
        w: i32,
        h: i32,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        radius: f32,
        sr: f32,
        sg: f32,
        sb: f32,
        alpha: f32,
    ) {
        let pad = (radius + 1.5).ceil() as i32;
        let min_x = (x0.min(x1).floor() as i32 - pad).max(0);
        let max_x = (x0.max(x1).ceil() as i32 + pad).min(w - 1);
        let min_y = (y0.min(y1).floor() as i32 - pad).max(0);
        let max_y = (y0.max(y1).ceil() as i32 + pad).min(h - 1);
        if min_x > max_x || min_y > max_y {
            return;
        }
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len2 = dx * dx + dy * dy;
        for py in min_y..=max_y {
            let cy_p = py as f32 + 0.5;
            let row = (py * w) as usize;
            for px in min_x..=max_x {
                let cx_p = px as f32 + 0.5;
                let t = if len2 > 1e-4 {
                    (((cx_p - x0) * dx + (cy_p - y0) * dy) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let dist = ((cx_p - (x0 + t * dx)).powi(2) + (cy_p - (y0 + t * dy)).powi(2)).sqrt();
                let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    blend_pixel(buf, (row + px as usize) * 4, sr, sg, sb, alpha * cov);
                }
            }
        }
    }

    fn render_laser_frame() {
        SURFACE.with(|cell| {
            let borrow = cell.borrow();
            let Some(surface) = borrow.as_ref() else {
                return;
            };
            let Ok(mut guard) = laser_cell().try_lock() else {
                return;
            };
            let Some(canvas) = guard.as_mut() else {
                return;
            };
            let now = Instant::now();
            canvas
                .segments
                .retain(|s| now.saturating_duration_since(s.created).as_millis() <= u128::from(LASER_LIFETIME_MS));
            let has_content = !canvas.segments.is_empty() || canvas.cursor.is_some();
            if !has_content && !canvas.had_content {
                return;
            }
            canvas.had_content = has_content;
            let byte_len = surface.width as usize * surface.height as usize * 4;
            let buf = unsafe { std::slice::from_raw_parts_mut(surface.bits, byte_len) };
            buf.fill(0);
            if has_content {
                let w = surface.width as i32;
                let h = surface.height as i32;
                let s = canvas.scale.clamp(1.0, 3.0) as f32;
                let glow_r = 5.5 * s;
                let core_r = 2.0 * s;
                for seg in &canvas.segments {
                    let age_ms = now.saturating_duration_since(seg.created).as_millis() as f32;
                    let fade = (1.0 - age_ms / LASER_LIFETIME_MS as f32).clamp(0.0, 1.0);
                    draw_capsule(
                        buf, w, h, seg.x0, seg.y0, seg.x1, seg.y1, glow_r, 239.0, 68.0, 68.0,
                        0.45 * fade,
                    );
                }
                for seg in &canvas.segments {
                    let age_ms = now.saturating_duration_since(seg.created).as_millis() as f32;
                    let fade = (1.0 - age_ms / LASER_LIFETIME_MS as f32).clamp(0.0, 1.0);
                    draw_capsule(
                        buf, w, h, seg.x0, seg.y0, seg.x1, seg.y1, core_r, 250.0, 250.0, 250.0,
                        0.92 * fade,
                    );
                }
                if let Some((cx, cy)) = canvas.cursor {
                    draw_capsule(
                        buf,
                        w,
                        h,
                        cx,
                        cy,
                        cx,
                        cy,
                        7.0 * s,
                        239.0,
                        68.0,
                        68.0,
                        0.55,
                    );
                    draw_capsule(
                        buf,
                        w,
                        h,
                        cx,
                        cy,
                        cx,
                        cy,
                        2.6 * s,
                        255.0,
                        255.0,
                        255.0,
                        0.98,
                    );
                }
            }
            drop(guard);
            unsafe {
                let dst_pt = POINT {
                    x: surface.rect.x,
                    y: surface.rect.y,
                };
                let size = SIZE {
                    cx: surface.width as i32,
                    cy: surface.height as i32,
                };
                let src_pt = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(
                    surface.hwnd,
                    ptr::null_mut(),
                    &dst_pt,
                    &size,
                    surface.mem_dc,
                    &src_pt,
                    0,
                    &blend,
                    ULW_ALPHA,
                );
            }
        });
    }

    unsafe extern "system" fn laser_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_TIMER && wparam == LASER_TIMER_ID {
            render_laser_frame();
            return 0;
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe fn create_laser_overlay(rect: PhysicalRect) -> Option<LaserOverlaySurface> {
        if rect.width == 0 || rect.height == 0 {
            return None;
        }
        let instance = GetModuleHandleW(ptr::null());
        let name = wide(OsStr::new("LlmClipperLaserOverlay"));
        let class = WNDCLASSW {
            lpfnWndProc: Some(laser_wnd_proc),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST,
            name.as_ptr(),
            ptr::null(),
            WS_POPUP,
            rect.x,
            rect.y,
            rect.width as i32,
            rect.height as i32,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        );
        if hwnd.is_null() {
            return None;
        }
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let mem_dc = CreateCompatibleDC(ptr::null_mut());
        if mem_dc.is_null() {
            DestroyWindow(hwnd);
            return None;
        }
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: rect.width as i32,
            biHeight: -(rect.height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        };
        let mut bits_ptr: *mut std::ffi::c_void = ptr::null_mut();
        let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, ptr::null_mut(), 0);
        if dib.is_null() || bits_ptr.is_null() {
            if !dib.is_null() {
                DeleteObject(dib);
            }
            DeleteDC(mem_dc);
            DestroyWindow(hwnd);
            return None;
        }
        let old_obj = SelectObject(mem_dc, dib);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(hwnd, LASER_TIMER_ID, 16, None);
        Some(LaserOverlaySurface {
            hwnd,
            mem_dc,
            dib,
            old_obj,
            bits: bits_ptr.cast::<u8>(),
            width: rect.width,
            height: rect.height,
            rect,
        })
    }

    fn send_menu_mask_key() {
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: MASK_VK,
                        wScan: 0,
                        dwFlags: 0,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: MASK_VK,
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        unsafe {
            SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
        }
    }

    fn parse_hotkey(hotkey: &str) -> Option<(bool, bool, bool, bool, String)> {
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut win = false;
        let mut key = String::new();
        for part in hotkey.split('+').map(str::trim).filter(|s| !s.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "alt" | "option" => alt = true,
                "shift" => shift = true,
                "win" | "super" | "meta" | "cmd" | "command" => win = true,
                other => key = other.to_ascii_uppercase(),
            }
        }
        (!key.is_empty()).then_some((ctrl, alt, shift, win, key))
    }

    fn down(vk: u16) -> bool {
        unsafe { (GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000) != 0 }
    }

    fn mouse_btn_down(label: &str) -> bool {
        match label {
            "LMB" => down(VK_LBUTTON),
            "RMB" => down(VK_RBUTTON),
            "MMB" => down(VK_MBUTTON),
            _ => false,
        }
    }

    fn is_ctrl_vk(vk: u16) -> bool {
        matches!(vk, VK_CONTROL | VK_LCONTROL | VK_RCONTROL)
    }

    fn is_alt_vk(vk: u16) -> bool {
        matches!(vk, VK_MENU | VK_LMENU | VK_RMENU)
    }

    fn is_shift_vk(vk: u16) -> bool {
        matches!(vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT)
    }

    fn is_win_vk(vk: u16) -> bool {
        matches!(vk, VK_LWIN | VK_RWIN)
    }

    fn is_modifier_vk(vk: u16) -> bool {
        is_ctrl_vk(vk) || is_alt_vk(vk) || is_shift_vk(vk) || is_win_vk(vk)
    }

    fn keycap_label(vk: u16) -> String {
        if is_ctrl_vk(vk) {
            return "Ctrl".into();
        }
        if is_alt_vk(vk) {
            return "Alt".into();
        }
        if is_shift_vk(vk) {
            return "Shift".into();
        }
        if is_win_vk(vk) {
            return "Win".into();
        }
        if (b'A' as u16..=b'Z' as u16).contains(&vk) || (b'0' as u16..=b'9' as u16).contains(&vk) {
            return char::from(vk as u8).to_string();
        }
        match vk {
            VK_RETURN => "Enter".into(),
            VK_TAB => "Tab".into(),
            VK_BACK => "Backspace".into(),
            VK_DELETE => "Delete".into(),
            VK_ESCAPE => "Esc".into(),
            VK_SPACE => "Space".into(),
            VK_LEFT => "Left".into(),
            VK_RIGHT => "Right".into(),
            VK_UP => "Up".into(),
            VK_DOWN => "Down".into(),
            VK_HOME => "Home".into(),
            VK_END => "End".into(),
            VK_PRIOR => "PageUp".into(),
            VK_NEXT => "PageDown".into(),
            VK_INSERT => "Insert".into(),
            VK_CAPITAL => "CapsLock".into(),
            VK_SNAPSHOT => "PrintScreen".into(),
            VK_NUMLOCK => "NumLock".into(),
            VK_SCROLL => "ScrollLock".into(),
            VK_PAUSE => "Pause".into(),
            VK_APPS => "Menu".into(),
            x if (VK_F1..=VK_F24).contains(&x) => format!("F{}", x - VK_F1 + 1),
            0x60..=0x69 => format!("Num{}", vk - 0x60),
            0x6A => "Num*".into(),
            0x6B => "Num+".into(),
            0x6D => "Num-".into(),
            0x6E => "Num.".into(),
            0x6F => "Num/".into(),
            0xBA => ";".into(),
            0xBB => "=".into(),
            0xBC => ",".into(),
            0xBD => "-".into(),
            0xBE => ".".into(),
            0xBF => "/".into(),
            0xC0 => "`".into(),
            0xDB => "[".into(),
            0xDC => "\\".into(),
            0xDD => "]".into(),
            0xDE => "'".into(),
            _ => format!("VK_{vk:02X}"),
        }
    }

    fn canonical_pressed(
        held_vks: &[u16],
        held_mouse: &[&'static str],
        extra_wheel: Option<&str>,
    ) -> (Vec<String>, Vec<String>) {
        let mut modifiers = Vec::new();
        if held_vks.iter().copied().any(is_ctrl_vk) {
            modifiers.push("Ctrl".to_string());
        }
        if held_vks.iter().copied().any(is_alt_vk) {
            modifiers.push("Alt".to_string());
        }
        if held_vks.iter().copied().any(is_shift_vk) {
            modifiers.push("Shift".to_string());
        }
        if held_vks.iter().copied().any(is_win_vk) {
            modifiers.push("Win".to_string());
        }
        let mut pressed = modifiers.clone();
        for &vk in held_vks {
            if !is_modifier_vk(vk) {
                let label = keycap_label(vk);
                if !pressed.contains(&label) {
                    pressed.push(label);
                }
            }
        }
        for &btn in held_mouse {
            if !pressed.iter().any(|p| p == btn) {
                pressed.push(btn.to_string());
            }
        }
        if let Some(wheel) = extra_wheel {
            if !pressed.iter().any(|p| p == wheel) {
                pressed.push(wheel.to_string());
            }
        }
        (modifiers, pressed)
    }

    fn map_mouse_coords(
        pt_x: i32,
        pt_y: i32,
        rect: PhysicalRect,
        video_w: u32,
        video_h: u32,
    ) -> (Option<i32>, Option<i32>, Option<f32>, Option<f32>, bool) {
        if rect.width == 0 || rect.height == 0 {
            return (None, None, None, None, false);
        }
        let rx = pt_x - rect.x;
        let ry = pt_y - rect.y;
        let rw = rect.width as i32;
        let rh = rect.height as i32;
        let inside = rx >= 0 && rx < rw && ry >= 0 && ry < rh;
        let xn = f64::from(rx) / f64::from(rect.width);
        let yn = f64::from(ry) / f64::from(rect.height);
        let vx = (xn * f64::from(video_w)).round() as i32;
        let vy = (yn * f64::from(video_h)).round() as i32;
        let x_norm = clipper_core::keylog::normalize_ratio(vx, video_w);
        let y_norm = clipper_core::keylog::normalize_ratio(vy, video_h);
        (Some(vx), Some(vy), Some(x_norm), Some(y_norm), inside)
    }

    fn push_laser_sample(active: &mut ActiveHook, pt_x: i32, pt_y: i32, t_ms: u64, force_start: bool) {
        let rect = active.rect;
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let rx = (pt_x - rect.x) as f32;
        let ry = (pt_y - rect.y) as f32;
        let inside = rx >= 0.0 && rx < rect.width as f32 && ry >= 0.0 && ry < rect.height as f32;

        if let Ok(mut cguard) = laser_cell().try_lock() {
            if let Some(canvas) = cguard.as_mut() {
                if inside {
                    let now = Instant::now();
                    if let Some((lx, ly, lt)) = canvas.last_pt {
                        let dist = ((rx - lx).powi(2) + (ry - ly).powi(2)).sqrt();
                        if dist >= 3.0 || now.saturating_duration_since(lt).as_millis() >= 16 {
                            if dist >= 1.5 {
                                canvas.segments.push(LaserSeg {
                                    x0: lx,
                                    y0: ly,
                                    x1: rx,
                                    y1: ry,
                                    created: now,
                                });
                            }
                            canvas.last_pt = Some((rx, ry, now));
                        }
                    } else {
                        canvas.last_pt = Some((rx, ry, now));
                    }
                    canvas.cursor = Some((rx, ry));
                } else {
                    canvas.cursor = None;
                    canvas.last_pt = None;
                }
            }
        }

        if !inside {
            return;
        }
        let (Some(vx), Some(vy), Some(x_norm), Some(y_norm), _) = map_mouse_coords(
            pt_x,
            pt_y,
            active.rect,
            active.video_width,
            active.video_height,
        ) else {
            return;
        };
        let point = AnnotationPoint {
            t_ms,
            x: vx,
            y: vy,
            x_norm,
            y_norm,
        };
        if let Some(stroke) = active.active_stroke.as_mut() {
            if let Some(last) = stroke.points.last() {
                let d = (((vx - last.x) as f64).hypot((vy - last.y) as f64)).abs();
                if d < 4.0 && !force_start {
                    return;
                }
            }
            stroke.points.push(point);
            stroke.t_end_ms = t_ms.saturating_add(LASER_LIFETIME_MS);
            active.alt_laser_used = true;
        } else if force_start || active.alt_held {
            active.active_stroke = Some(Annotation {
                id: 0,
                tool: AnnotationTool::Laser,
                color: LASER_COLOR.into(),
                t_start_ms: t_ms,
                t_end_ms: t_ms.saturating_add(LASER_LIFETIME_MS),
                points: vec![point],
                bbox: None,
                note: Some("live_alt_laser".into()),
                before_video_start: false,
                after_video_end: false,
            });
            if !force_start {
                active.alt_laser_used = true;
            }
        }
    }

    fn finalize_laser_stroke(active: &mut ActiveHook, end_ms: u64) {
        if let Ok(mut cguard) = laser_cell().try_lock() {
            if let Some(canvas) = cguard.as_mut() {
                canvas.cursor = None;
                canvas.last_pt = None;
            }
        }
        let held_long = active
            .alt_started_at
            .take()
            .is_some_and(|t| t.elapsed().as_millis() >= u128::from(LASER_HOLD_MIN_MS));
        if let Some(mut stroke) = active.active_stroke.take() {
            if !active.alt_other_key
                && (stroke.points.len() >= 2 || (!stroke.points.is_empty() && held_long))
            {
                let last_t = stroke.points.last().map_or(end_ms, |p| p.t_ms);
                stroke.t_end_ms = last_t.max(end_ms).saturating_add(LASER_LIFETIME_MS);
                if active.completed_annotations.len() < 200 {
                    active.completed_annotations.push(stroke);
                }
            }
        }
    }

    unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let is_down = code >= 0 && (wparam == WM_KEYDOWN as WPARAM || wparam == WM_SYSKEYDOWN as WPARAM);
        let is_up = code >= 0 && (wparam == WM_KEYUP as WPARAM || wparam == WM_SYSKEYUP as WPARAM);
        let mut inject_mask = false;
        if is_down || is_up {
            let info = &*(lparam as *const KBDLLHOOKSTRUCT);
            let vk = info.vkCode as u16;
            if vk == MASK_VK {
                return CallNextHookEx(ptr::null_mut(), code, wparam, lparam);
            }
            if let Ok(mut guard) = active_cell().try_lock() {
                if let Some(active) = guard.as_mut() {
                    let t_ms = active.started.elapsed().as_millis() as u64;
                    if active.live_laser {
                        if is_down && is_alt_vk(vk) {
                            let other_mod = down(VK_CONTROL)
                                || down(VK_LCONTROL)
                                || down(VK_RCONTROL)
                                || down(VK_SHIFT)
                                || down(VK_LSHIFT)
                                || down(VK_RSHIFT)
                                || down(VK_LWIN)
                                || down(VK_RWIN);
                            if !active.alt_held && !other_mod {
                                active.alt_held = true;
                                active.alt_other_key = false;
                                active.alt_laser_used = false;
                                active.alt_started_at = Some(Instant::now());
                                let mut pt = POINT::default();
                                if GetCursorPos(&mut pt) != 0 {
                                    push_laser_sample(active, pt.x, pt.y, t_ms, true);
                                }
                                let _ = active.laser_tx.try_send(true);
                            }
                        } else if is_down && !is_alt_vk(vk) && active.alt_held {
                            active.alt_other_key = true;
                            active.active_stroke = None;
                            if let Ok(mut cguard) = laser_cell().try_lock() {
                                if let Some(canvas) = cguard.as_mut() {
                                    canvas.cursor = None;
                                    canvas.last_pt = None;
                                }
                            }
                            let _ = active.laser_tx.try_send(false);
                        } else if is_up && is_alt_vk(vk) && active.alt_held {
                            let held_long = active
                                .alt_started_at
                                .is_some_and(|t| t.elapsed().as_millis() >= u128::from(LASER_HOLD_MIN_MS));
                            let used = (active.alt_laser_used || (held_long && active.active_stroke.is_some()))
                                && !active.alt_other_key;
                            finalize_laser_stroke(active, t_ms);
                            active.alt_held = false;
                            active.alt_other_key = false;
                            active.alt_laser_used = false;
                            let _ = active.laser_tx.try_send(false);
                            if used {
                                inject_mask = true;
                            }
                        }
                    }

                    if active.capture_keyboard {
                        if is_down {
                            active.held_vks.retain(|&other| other == vk || down(other));
                            if !active.held_vks.contains(&vk) {
                                let label = keycap_label(vk);
                                let ctrl = down(VK_CONTROL)
                                    || down(VK_LCONTROL)
                                    || down(VK_RCONTROL)
                                    || active.held_vks.iter().copied().any(is_ctrl_vk);
                                let alt = down(VK_MENU)
                                    || down(VK_LMENU)
                                    || down(VK_RMENU)
                                    || active.held_vks.iter().copied().any(is_alt_vk);
                                let shift = down(VK_SHIFT)
                                    || down(VK_LSHIFT)
                                    || down(VK_RSHIFT)
                                    || active.held_vks.iter().copied().any(is_shift_vk);
                                let win = down(VK_LWIN)
                                    || down(VK_RWIN)
                                    || active.held_vks.iter().copied().any(is_win_vk);
                                let is_stop_hotkey = !is_modifier_vk(vk)
                                    && active
                                        .ignore_combo
                                        .as_ref()
                                        .is_some_and(|(ic, ia, is, iw, ik)| {
                                            *ic == ctrl
                                                && *ia == alt
                                                && *is == shift
                                                && *iw == win
                                                && ik.eq_ignore_ascii_case(&label)
                                        });
                                if !is_stop_hotkey {
                                    active.held_vks.push(vk);
                                    let (modifiers, pressed_keys) =
                                        canonical_pressed(&active.held_vks, &active.held_mouse, None);
                                    let _ = active.live_tx.try_send(pressed_keys.clone());
                                    let (kind, event_label) = if pressed_keys.len() > 1 {
                                        (KeyEventKind::Shortcut, pressed_keys.join("+"))
                                    } else {
                                        (KeyEventKind::Key, label)
                                    };
                                    if active.events.len() < 10_000 {
                                        active.events.push(KeyEvent {
                                            t_ms,
                                            kind,
                                            label: event_label,
                                            text: None,
                                            modifiers,
                                            action: KeyAction::Down,
                                            pressed_keys,
                                            ..Default::default()
                                        });
                                    }
                                }
                            }
                        } else if let Some(pos) = active.held_vks.iter().position(|&held| held == vk) {
                            active.held_vks.remove(pos);
                            let (modifiers, pressed_keys) =
                                canonical_pressed(&active.held_vks, &active.held_mouse, None);
                            let _ = active.live_tx.try_send(pressed_keys.clone());
                            if active.events.len() < 10_000 {
                                active.events.push(KeyEvent {
                                    t_ms,
                                    kind: KeyEventKind::Key,
                                    label: keycap_label(vk),
                                    text: None,
                                    modifiers,
                                    action: KeyAction::Up,
                                    pressed_keys,
                                    ..Default::default()
                                });
                            }
                        }
                    }
                }
            }
        }
        if inject_mask {
            send_menu_mask_key();
        }
        CallNextHookEx(ptr::null_mut(), code, wparam, lparam)
    }

    unsafe extern "system" fn mouse_hook_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 {
            let msg = wparam as u32;
            let is_move = msg == WM_MOUSEMOVE;
            let button_action: Option<(&'static str, KeyAction)> = match msg {
                WM_LBUTTONDOWN => Some(("LMB", KeyAction::Down)),
                WM_LBUTTONUP => Some(("LMB", KeyAction::Up)),
                WM_RBUTTONDOWN => Some(("RMB", KeyAction::Down)),
                WM_RBUTTONUP => Some(("RMB", KeyAction::Up)),
                WM_MBUTTONDOWN => Some(("MMB", KeyAction::Down)),
                WM_MBUTTONUP => Some(("MMB", KeyAction::Up)),
                _ => None,
            };
            let is_wheel = msg == WM_MOUSEWHEEL;
            if is_move || button_action.is_some() || is_wheel {
                let info = &*(lparam as *const MSLLHOOKSTRUCT);
                if let Ok(mut guard) = active_cell().try_lock() {
                    if let Some(active) = guard.as_mut() {
                        let t_ms = active.started.elapsed().as_millis() as u64;
                        if is_move && active.live_laser && active.alt_held && !active.alt_other_key {
                            push_laser_sample(active, info.pt.x, info.pt.y, t_ms, false);
                        }
                        if active.capture_mouse && (button_action.is_some() || is_wheel) {
                            let (x, y, x_norm, y_norm, inside) = map_mouse_coords(
                                info.pt.x,
                                info.pt.y,
                                active.rect,
                                active.video_width,
                                active.video_height,
                            );
                            if let Some((btn, action)) = button_action {
                                match action {
                                    KeyAction::Down => {
                                        active
                                            .held_mouse
                                            .retain(|&other| other == btn || mouse_btn_down(other));
                                        if !active.held_mouse.contains(&btn) {
                                            active.held_mouse.push(btn);
                                            let (modifiers, pressed_keys) = canonical_pressed(
                                                &active.held_vks,
                                                &active.held_mouse,
                                                None,
                                            );
                                            let _ = active.live_tx.try_send(pressed_keys.clone());
                                            let label = if modifiers.is_empty() {
                                                btn.to_string()
                                            } else {
                                                format!("{}+{btn}", modifiers.join("+"))
                                            };
                                            if active.events.len() < 10_000 {
                                                active.events.push(KeyEvent {
                                                    t_ms,
                                                    kind: KeyEventKind::MouseClick,
                                                    label,
                                                    text: None,
                                                    modifiers,
                                                    action: KeyAction::Down,
                                                    pressed_keys,
                                                    x,
                                                    y,
                                                    x_norm,
                                                    y_norm,
                                                    inside_region: Some(inside),
                                                    wheel_delta: None,
                                                    ..Default::default()
                                                });
                                            }
                                        }
                                    }
                                    KeyAction::Up => {
                                        if let Some(pos) =
                                            active.held_mouse.iter().position(|&held| held == btn)
                                        {
                                            active.held_mouse.remove(pos);
                                            let (modifiers, pressed_keys) = canonical_pressed(
                                                &active.held_vks,
                                                &active.held_mouse,
                                                None,
                                            );
                                            let _ = active.live_tx.try_send(pressed_keys.clone());
                                            if active.events.len() < 10_000 {
                                                active.events.push(KeyEvent {
                                                    t_ms,
                                                    kind: KeyEventKind::MouseClick,
                                                    label: btn.to_string(),
                                                    text: None,
                                                    modifiers,
                                                    action: KeyAction::Up,
                                                    pressed_keys,
                                                    x,
                                                    y,
                                                    x_norm,
                                                    y_norm,
                                                    inside_region: Some(inside),
                                                    wheel_delta: None,
                                                    ..Default::default()
                                                });
                                            }
                                        }
                                    }
                                }
                            } else if is_wheel {
                                let delta = ((info.mouseData >> 16) & 0xFFFF) as u16 as i16;
                                let wheel_label = if delta >= 0 { "Wheel ↑" } else { "Wheel ↓" };
                                let (modifiers, pressed_keys) = canonical_pressed(
                                    &active.held_vks,
                                    &active.held_mouse,
                                    Some(wheel_label),
                                );
                                let _ = active.live_tx.try_send(pressed_keys.clone());
                                let label = if modifiers.is_empty() {
                                    wheel_label.to_string()
                                } else {
                                    format!("{}+{wheel_label}", modifiers.join("+"))
                                };
                                if active.events.len() < 10_000 {
                                    active.events.push(KeyEvent {
                                        t_ms,
                                        kind: KeyEventKind::MouseWheel,
                                        label,
                                        text: None,
                                        modifiers,
                                        action: KeyAction::Down,
                                        pressed_keys,
                                        x,
                                        y,
                                        x_norm,
                                        y_norm,
                                        inside_region: Some(inside),
                                        wheel_delta: Some(delta),
                                        ..Default::default()
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        CallNextHookEx(ptr::null_mut(), code, wparam, lparam)
    }

    pub struct KeystrokeRecorder {
        thread_id: u32,
        hook_handle: Option<JoinHandle<()>>,
        pub_handle: Option<JoinHandle<()>>,
        laser_pub_handle: Option<JoinHandle<()>>,
        stopped: bool,
    }

    impl KeystrokeRecorder {
        pub fn start(
            config: InputCaptureConfig,
            on_keys: impl Fn(Vec<String>) + Send + 'static,
            on_laser: impl Fn(bool) + Send + 'static,
        ) -> io::Result<Self> {
            let (live_tx, live_rx) = mpsc::sync_channel::<Vec<String>>(64);
            let pub_handle = thread::spawn(move || {
                while let Ok(keys) = live_rx.recv() {
                    on_keys(keys);
                }
            });
            let (laser_tx, laser_rx) = mpsc::sync_channel::<bool>(32);
            let laser_pub_handle = thread::spawn(move || {
                while let Ok(active) = laser_rx.recv() {
                    on_laser(active);
                }
            });
            {
                let mut lguard = laser_cell().lock().unwrap();
                *lguard = config.live_laser.then_some(LiveLaserCanvas {
                    cursor: None,
                    last_pt: None,
                    segments: Vec::new(),
                    scale: config.scale_factor,
                    had_content: false,
                });
            }
            {
                let mut guard = active_cell().lock().unwrap();
                *guard = Some(ActiveHook {
                    started: Instant::now(),
                    started_wall_ms: clipper_core::now_ms(),
                    capture_keyboard: config.capture_keyboard,
                    capture_mouse: config.capture_mouse,
                    live_laser: config.live_laser,
                    ignore_combo: parse_hotkey(&config.ignore_hotkey),
                    rect: config.rect,
                    video_width: config.video_width,
                    video_height: config.video_height,
                    held_vks: Vec::new(),
                    held_mouse: Vec::new(),
                    events: Vec::new(),
                    live_tx,
                    laser_tx,
                    alt_held: false,
                    alt_other_key: false,
                    alt_started_at: None,
                    alt_laser_used: false,
                    active_stroke: None,
                    completed_annotations: Vec::new(),
                });
            }
            let install_kb = config.capture_keyboard || config.live_laser;
            let install_mouse = config.capture_mouse || config.live_laser;
            let live_laser = config.live_laser;
            let rect = config.rect;
            let (tx, rx) = mpsc::sync_channel::<io::Result<u32>>(1);
            let hook_handle = thread::spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                let _surface_guard = if live_laser {
                    SURFACE.with(|cell| {
                        *cell.borrow_mut() = create_laser_overlay(rect);
                    });
                    struct SurfaceDrop;
                    impl Drop for SurfaceDrop {
                        fn drop(&mut self) {
                            SURFACE.with(|cell| {
                                *cell.borrow_mut() = None;
                            });
                        }
                    }
                    Some(SurfaceDrop)
                } else {
                    None
                };
                let kb_hook: HHOOK = if install_kb {
                    let h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), ptr::null_mut(), 0);
                    if h.is_null() {
                        let _ = tx.send(Err(io::Error::last_os_error()));
                        return;
                    }
                    h
                } else {
                    ptr::null_mut()
                };
                let mouse_hook: HHOOK = if install_mouse {
                    let h = SetWindowsHookExW(
                        WH_MOUSE_LL,
                        Some(mouse_hook_proc),
                        ptr::null_mut(),
                        0,
                    );
                    if h.is_null() {
                        let err = io::Error::last_os_error();
                        if !kb_hook.is_null() {
                            UnhookWindowsHookEx(kb_hook);
                        }
                        let _ = tx.send(Err(err));
                        return;
                    }
                    h
                } else {
                    ptr::null_mut()
                };
                if let Some(active) = active_cell().lock().unwrap().as_mut() {
                    active.started = Instant::now();
                    active.started_wall_ms = clipper_core::now_ms();
                }
                let _ = tx.send(Ok(tid));
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if !kb_hook.is_null() {
                    UnhookWindowsHookEx(kb_hook);
                }
                if !mouse_hook.is_null() {
                    UnhookWindowsHookEx(mouse_hook);
                }
            });
            let thread_id = match rx.recv() {
                Ok(Ok(tid)) => tid,
                Ok(Err(err)) => {
                    *active_cell().lock().unwrap() = None;
                    *laser_cell().lock().unwrap() = None;
                    let _ = hook_handle.join();
                    let _ = pub_handle.join();
                    let _ = laser_pub_handle.join();
                    return Err(err);
                }
                Err(_) => {
                    *active_cell().lock().unwrap() = None;
                    *laser_cell().lock().unwrap() = None;
                    let _ = hook_handle.join();
                    let _ = pub_handle.join();
                    let _ = laser_pub_handle.join();
                    return Err(io::Error::other("input hook thread exited unexpectedly"));
                }
            };
            Ok(Self {
                thread_id,
                hook_handle: Some(hook_handle),
                pub_handle: Some(pub_handle),
                laser_pub_handle: Some(laser_pub_handle),
                stopped: false,
            })
        }

        fn shutdown(&mut self) -> CaptureResult {
            if !self.stopped {
                self.stopped = true;
                unsafe {
                    PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
                }
                if let Some(handle) = self.hook_handle.take() {
                    let _ = handle.join();
                }
            }
            *laser_cell().lock().unwrap() = None;
            let result = active_cell()
                .lock()
                .unwrap()
                .take()
                .map(|mut a| {
                    let end_ms = a.started.elapsed().as_millis() as u64;
                    if a.alt_held {
                        finalize_laser_stroke(&mut a, end_ms);
                    }
                    CaptureResult {
                        hook_started: Some(a.started),
                        hook_started_wall_ms: Some(a.started_wall_ms),
                        events: a.events,
                        annotations: a.completed_annotations,
                    }
                })
                .unwrap_or_default();
            if let Some(handle) = self.pub_handle.take() {
                let _ = handle.join();
            }
            if let Some(handle) = self.laser_pub_handle.take() {
                let _ = handle.join();
            }
            result
        }

        pub fn finish(mut self) -> CaptureResult {
            self.shutdown()
        }
    }

    impl Drop for KeystrokeRecorder {
        fn drop(&mut self) {
            if !self.stopped {
                let _ = self.shutdown();
            }
        }
    }
}

pub use keyhook::KeystrokeRecorder;
