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
    use super::super::InputCaptureConfig;
    use clipper_core::{
        geometry::PhysicalRect,
        keylog::{KeyAction, KeyEvent, KeyEventKind},
    };
    use std::{
        io, ptr,
        sync::{mpsc, Mutex, OnceLock},
        thread::{self, JoinHandle},
        time::Instant,
    };
    use windows_sys::Win32::{
        Foundation::{LPARAM, LRESULT, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, VK_APPS, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN,
                VK_END, VK_ESCAPE, VK_F1, VK_F24, VK_HOME, VK_INSERT, VK_LBUTTON, VK_LCONTROL,
                VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MBUTTON, VK_MENU, VK_NEXT, VK_NUMLOCK,
                VK_PAUSE, VK_PRIOR, VK_RBUTTON, VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU,
                VK_RSHIFT, VK_RWIN, VK_SCROLL, VK_SHIFT, VK_SNAPSHOT, VK_SPACE, VK_TAB, VK_UP,
            },
            WindowsAndMessaging::{
                CallNextHookEx, DispatchMessageW, GetMessageW, PostThreadMessageW,
                SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT,
                MSG, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP,
                WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEWHEEL, WM_QUIT,
                WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
            },
        },
    };

    struct ActiveHook {
        started: Instant,
        ignore_combo: Option<(bool, bool, bool, bool, String)>,
        rect: PhysicalRect,
        video_width: u32,
        video_height: u32,
        held_vks: Vec<u16>,
        held_mouse: Vec<&'static str>,
        events: Vec<KeyEvent>,
        live_tx: mpsc::SyncSender<Vec<String>>,
    }

    static ACTIVE: OnceLock<Mutex<Option<ActiveHook>>> = OnceLock::new();

    fn active_cell() -> &'static Mutex<Option<ActiveHook>> {
        ACTIVE.get_or_init(|| Mutex::new(None))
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
        let x_norm = ((xn * 10_000.0).round() / 10_000.0) as f32;
        let y_norm = ((yn * 10_000.0).round() / 10_000.0) as f32;
        (Some(vx), Some(vy), Some(x_norm), Some(y_norm), inside)
    }

    unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let is_down = code >= 0 && (wparam == WM_KEYDOWN as WPARAM || wparam == WM_SYSKEYDOWN as WPARAM);
        let is_up = code >= 0 && (wparam == WM_KEYUP as WPARAM || wparam == WM_SYSKEYUP as WPARAM);
        if is_down || is_up {
            let info = &*(lparam as *const KBDLLHOOKSTRUCT);
            let vk = info.vkCode as u16;
            if let Ok(mut guard) = active_cell().try_lock() {
                if let Some(active) = guard.as_mut() {
                    let t_ms = active.started.elapsed().as_millis() as u64;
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
        CallNextHookEx(ptr::null_mut(), code, wparam, lparam)
    }

    unsafe extern "system" fn mouse_hook_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 {
            let msg = wparam as u32;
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
            if button_action.is_some() || is_wheel {
                let info = &*(lparam as *const MSLLHOOKSTRUCT);
                if let Ok(mut guard) = active_cell().try_lock() {
                    if let Some(active) = guard.as_mut() {
                        let t_ms = active.started.elapsed().as_millis() as u64;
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
                                });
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
        stopped: bool,
    }

    impl KeystrokeRecorder {
        pub fn start(
            config: InputCaptureConfig,
            on_keys: impl Fn(Vec<String>) + Send + 'static,
        ) -> io::Result<Self> {
            let (live_tx, live_rx) = mpsc::sync_channel::<Vec<String>>(64);
            let pub_handle = thread::spawn(move || {
                while let Ok(keys) = live_rx.recv() {
                    on_keys(keys);
                }
            });
            {
                let mut guard = active_cell().lock().unwrap();
                *guard = Some(ActiveHook {
                    started: Instant::now(),
                    ignore_combo: parse_hotkey(&config.ignore_hotkey),
                    rect: config.rect,
                    video_width: config.video_width,
                    video_height: config.video_height,
                    held_vks: Vec::new(),
                    held_mouse: Vec::new(),
                    events: Vec::new(),
                    live_tx,
                });
            }
            let capture_keyboard = config.capture_keyboard;
            let capture_mouse = config.capture_mouse;
            let (tx, rx) = mpsc::sync_channel::<io::Result<u32>>(1);
            let hook_handle = thread::spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                let kb_hook: HHOOK = if capture_keyboard {
                    let h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), ptr::null_mut(), 0);
                    if h.is_null() {
                        let _ = tx.send(Err(io::Error::last_os_error()));
                        return;
                    }
                    h
                } else {
                    ptr::null_mut()
                };
                let mouse_hook: HHOOK = if capture_mouse {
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
                    let _ = hook_handle.join();
                    let _ = pub_handle.join();
                    return Err(err);
                }
                Err(_) => {
                    *active_cell().lock().unwrap() = None;
                    let _ = hook_handle.join();
                    let _ = pub_handle.join();
                    return Err(io::Error::other("input hook thread exited unexpectedly"));
                }
            };
            Ok(Self {
                thread_id,
                hook_handle: Some(hook_handle),
                pub_handle: Some(pub_handle),
                stopped: false,
            })
        }

        fn shutdown(&mut self) -> Vec<KeyEvent> {
            if !self.stopped {
                self.stopped = true;
                unsafe {
                    PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
                }
                if let Some(handle) = self.hook_handle.take() {
                    let _ = handle.join();
                }
            }
            let events = active_cell()
                .lock()
                .unwrap()
                .take()
                .map(|a| a.events)
                .unwrap_or_default();
            if let Some(handle) = self.pub_handle.take() {
                let _ = handle.join();
            }
            events
        }

        pub fn finish(mut self) -> Vec<KeyEvent> {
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
