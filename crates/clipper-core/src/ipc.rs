use crate::{
    config::{Language, Settings},
    ring::{ring_path, Clip},
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    path::PathBuf,
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_secs(2);
const MAX_MESSAGE: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum DaemonState {
    #[default]
    Idle,
    Selecting,
    Recording,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Status {
    pub version: String,
    pub state: DaemonState,
    pub settings: Settings,
    pub hotkey: String,
    pub clipboard_seq: Option<u64>,
    pub cache_count: usize,
    pub cache_bytes: u64,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum CopyMode {
    File,
    PathText,
    Keystrokes,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum IpcRequest {
    Ping,
    WakeOverlay,
    StopRecording,
    CancelRecording,
    ListClips { limit: usize },
    TouchClipLease { clip_id: String },
    CopyClip { clip_id: String, mode: CopyMode },
    TriggerNativeSaveDialog { clip_id: String },
    OpenAnnotator { clip_id: String },
    SetLanguage { language: Language },
    PurgeExpired,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", content = "data")]
pub enum IpcResponse {
    Status(Box<Status>),
    Clips(Vec<Clip>),
    Clip(Clip),
    Purged(usize),
    Ok,
    Error { code: String, message: String },
}

impl IpcResponse {
    pub fn error(code: &str, message: impl Into<String>) -> Self {
        Self::Error {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Endpoint(PathBuf);

impl Endpoint {
    pub fn current() -> io::Result<Self> {
        let parent = ring_path()?
            .parent()
            .ok_or_else(|| io::Error::other("missing cache parent"))?
            .to_owned();
        let suffix = std::env::var("LLM_CLIPPER_IPC_SUFFIX").ok();
        Self::at(parent, suffix.as_deref())
    }

    pub fn at(parent: PathBuf, suffix: Option<&str>) -> io::Result<Self> {
        let suffix = suffix.unwrap_or_default();
        if !suffix
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid endpoint suffix",
            ));
        }
        #[cfg(unix)]
        let path = parent.join(format!("clipper{suffix}.sock"));
        #[cfg(windows)]
        let path = {
            let _ = parent;
            PathBuf::from(format!(
                r"\\.\pipe\llm-clipper-{}{suffix}",
                platform::user_sid()?
            ))
        };
        Ok(Self(path))
    }

    pub fn call(&self, request: &IpcRequest) -> io::Result<IpcResponse> {
        platform::call(self, request)
    }

    pub fn serve(self, handler: impl Fn(IpcRequest) -> IpcResponse) -> io::Result<()> {
        platform::serve(self, handler)
    }
}

fn write_message(stream: &mut impl Write, item: &impl Serialize) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(item)?;
    bytes.push(b'\n');
    stream.write_all(&bytes)?;
    stream.flush()
}

fn read_message<T: DeserializeOwned>(stream: impl Read) -> io::Result<T> {
    let mut bytes = Vec::new();
    BufReader::new(stream.take(MAX_MESSAGE)).read_until(b'\n', &mut bytes)?;
    if bytes.last() != Some(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete IPC message",
        ));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::{
        fs,
        os::unix::{
            fs::{FileTypeExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    };

    pub fn call(endpoint: &Endpoint, request: &IpcRequest) -> io::Result<IpcResponse> {
        let mut stream = UnixStream::connect(&endpoint.0)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        write_message(&mut stream, request)?;
        read_message(stream)
    }

    pub fn serve(
        endpoint: Endpoint,
        handler: impl Fn(IpcRequest) -> IpcResponse,
    ) -> io::Result<()> {
        let path = &endpoint.0;
        if let Some(parent) = path.parent() {
            crate::private_directory(parent)?;
        }
        let listener = match UnixListener::bind(path) {
            Ok(listener) => listener,
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                if !fs::symlink_metadata(path)?.file_type().is_socket()
                    || !UnixStream::connect(path)
                        .is_err_and(|error| error.kind() == io::ErrorKind::ConnectionRefused)
                {
                    return Err(error);
                }
                fs::remove_file(path)?;
                UnixListener::bind(path)?
            }
            Err(error) => return Err(error),
        };
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        for stream in listener.incoming() {
            let mut stream = stream?;
            stream.set_read_timeout(Some(TIMEOUT))?;
            stream.set_write_timeout(Some(TIMEOUT))?;
            let reply = match read_message(&stream) {
                Ok(request) => handler(request),
                Err(error) => IpcResponse::error("invalid_request", error.to_string()),
            };
            let _ = write_message(&mut stream, &reply);
        }
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        ffi::c_void,
        fs::{File, OpenOptions},
        os::windows::{
            ffi::OsStrExt,
            io::{AsRawHandle, FromRawHandle},
        },
        ptr, thread,
        time::Instant,
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE},
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            },
            GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        },
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
        System::{
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PeekNamedPipe,
                PIPE_REJECT_REMOTE_CLIENTS,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };

    pub fn user_sid() -> io::Result<String> {
        unsafe {
            let mut token = ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut bytes = 0;
            GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut bytes);
            let mut buffer = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
            let result = GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                bytes,
                &mut bytes,
            );
            let error = io::Error::last_os_error();
            CloseHandle(token);
            if result == 0 {
                return Err(error);
            }
            let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
            let mut sid = ptr::null_mut();
            if ConvertSidToStringSidW(user.User.Sid, &mut sid) == 0 {
                return Err(io::Error::last_os_error());
            }
            let length = (0..).take_while(|&index| *sid.add(index) != 0).count();
            let value = String::from_utf16_lossy(std::slice::from_raw_parts(sid, length));
            LocalFree(sid.cast());
            Ok(value)
        }
    }

    fn available(file: &File) -> io::Result<u32> {
        let mut bytes = 0;
        if unsafe {
            PeekNamedPipe(
                file.as_raw_handle(),
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &mut bytes,
                ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(bytes)
    }

    fn read_pipe<T: DeserializeOwned>(mut file: &File) -> io::Result<T> {
        let start = Instant::now();
        let mut buffer = Vec::new();
        let mut chunk = [0; 4096];
        while start.elapsed() < TIMEOUT && (buffer.len() as u64) < MAX_MESSAGE {
            let bytes = (available(file)? as usize).min(chunk.len());
            if bytes == 0 {
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            let bytes = file.read(&mut chunk[..bytes])?;
            buffer.extend_from_slice(&chunk[..bytes]);
            if buffer.contains(&b'\n') {
                return read_message(buffer.as_slice());
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "IPC read timed out",
        ))
    }

    pub fn call(endpoint: &Endpoint, request: &IpcRequest) -> io::Result<IpcResponse> {
        use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;
        let start = Instant::now();
        let mut file = loop {
            match OpenOptions::new().read(true).write(true).open(&endpoint.0) {
                Ok(file) => break file,
                Err(error)
                    if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                        && start.elapsed() < TIMEOUT =>
                {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => return Err(error),
            }
        };
        write_message(&mut file, request)?;
        read_pipe(&file)
    }

    pub fn serve(
        endpoint: Endpoint,
        handler: impl Fn(IpcRequest) -> IpcResponse,
    ) -> io::Result<()> {
        let name: Vec<_> = endpoint.0.as_os_str().encode_wide().chain([0]).collect();
        let sddl: Vec<_> = format!("D:P(A;;GA;;;{})", user_sid()?)
            .encode_utf16()
            .chain([0])
            .collect();
        let mut descriptor: *mut c_void = ptr::null_mut();
        let pipe = unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor,
                ptr::null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let security = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let pipe = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                MAX_MESSAGE as u32,
                4096,
                2000,
                &security,
            );
            let error = io::Error::last_os_error();
            LocalFree(descriptor);
            if pipe == INVALID_HANDLE_VALUE {
                return Err(error);
            }
            File::from_raw_handle(pipe)
        };
        loop {
            if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), ptr::null_mut()) } == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) {
                    return Err(error);
                }
            }
            let reply = match read_pipe(&pipe) {
                Ok(request) => handler(request),
                Err(error) => IpcResponse::error("invalid_request", error.to_string()),
            };
            if write_message(&mut &pipe, &reply).is_ok() {
                // Wait for the client to read and close before discarding any buffered bytes.
                let start = Instant::now();
                while start.elapsed() < TIMEOUT && available(&pipe).is_ok() {
                    thread::sleep(Duration::from_millis(2));
                }
            }
            unsafe {
                DisconnectNamedPipe(pipe.as_raw_handle());
            }
        }
    }
}
