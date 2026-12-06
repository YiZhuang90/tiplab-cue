use base64::{engine::general_purpose::STANDARD, Engine as _};
use clipper_core::{
    config::{settings_path, Language, Settings},
    ipc::{CopyMode, Endpoint, IpcRequest, IpcResponse},
    keylog::load_summary_bounded,
    now_ms,
    ring::{companion_events_path, ring_path, Clip, Ring},
};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, BufRead, Read, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const URI: &str = "ui://llm-clipper/app.html";
const MIME: &str = "text/html;profile=mcp-app";
const HTML: &str = include_str!("../../../dist/app.html");
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn call(request: IpcRequest) -> io::Result<IpcResponse> {
    Endpoint::current()?.call(&request)
}

fn cached_clips() -> Vec<Clip> {
    ring_path()
        .and_then(|path| Ring::read_only(path).list())
        .unwrap_or_default()
}

fn clips(limit: usize) -> Vec<Clip> {
    if let Ok(IpcResponse::Clips(clips)) = call(IpcRequest::ListClips { limit }) {
        return clips;
    }
    cached_clips().into_iter().take(limit).collect()
}

fn state() -> Value {
    let (online, status, settings, count, bytes) = match call(IpcRequest::Ping) {
        Ok(IpcResponse::Status(status)) => (
            true,
            json!(status),
            status.settings.clone(),
            status.cache_count,
            status.cache_bytes,
        ),
        _ => {
            let cached = cached_clips();
            let settings = settings_path()
                .and_then(|path| Settings::load(&path))
                .unwrap_or_default();
            (
                false,
                Value::Null,
                settings,
                cached.len(),
                cached.iter().map(|clip| clip.size_bytes).sum(),
            )
        }
    };
    let encoding = settings.encoding();
    let mut budget = 140_000usize;
    let recent: Vec<_> = clips(5)
        .into_iter()
        .map(|clip| {
            let mut entry = clip_summary(&clip);
            if let Ok(file) = fs::File::open(&clip.poster_path) {
                let limit = budget.min(28_000);
                let mut bytes = Vec::new();
                if file.take(limit as u64 + 1).read_to_end(&mut bytes).is_ok()
                    && !bytes.is_empty()
                    && bytes.len() <= limit
                {
                    budget -= bytes.len();
                    entry["poster"] =
                        json!(format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes)));
                }
            }
            entry
        })
        .collect();
    json!({"online":online,"status":status,"settings":settings,"cache_count":count,"cache_bytes":bytes,"clips":recent,
        "encoding":{"fps":encoding.fps,"crf":encoding.crf,"max_edge":encoding.max_edge,"scale_percent":encoding.scale_percent,"max_bitrate_kbps":encoding.max_bitrate_kbps}})
}

fn clip_summary(clip: &Clip) -> Value {
    let mut entry = json!({
        "clip_id": clip.clip_id,
        "mp4_path": clip.mp4_path,
        "created_at_ms": clip.created_at_ms,
        "duration_ms": clip.duration_ms,
        "width": clip.width,
        "height": clip.height,
        "region_height": clip.region_height(),
        "banner_height_px": clip.banner_height_px,
        "fps": clip.fps,
        "size_bytes": clip.size_bytes,
        "has_audio": clip.has_audio,
        "has_keystrokes": clip.has_keystrokes,
        "keystroke_count": clip.keystroke_count,
        "has_mouse_events": clip.has_mouse_events,
        "mouse_event_count": clip.mouse_event_count,
        "annotation_count": clip.annotation_count,
        "expires_at_ms": clip.expires_at_ms
    });
    if let Some(events_path) = companion_events_path(&clip.mp4_path) {
        entry["events_path"] = json!(events_path);
        if let Some(summary) = load_summary_bounded(&events_path, 80, 8192) {
            entry["keystrokes_summary"] = json!(summary);
        }
    }
    entry
}

fn result(message: &str, payload: Value) -> Value {
    json!({"content":[{"type":"text","text":message}],"structuredContent":payload})
}

fn failure(message: &str) -> Value {
    json!({"content":[{"type":"text","text":message}],"isError":true})
}

fn latest(count: usize) -> Value {
    let mut latest = Vec::new();
    for clip in clips(12) {
        if clip.expires_at_ms <= now_ms() || !clip.mp4_path.is_file() {
            continue;
        }
        let clip = match call(IpcRequest::TouchClipLease {
            clip_id: clip.clip_id.clone(),
        }) {
            Ok(IpcResponse::Clip(clip)) => clip,
            Ok(_) => continue,
            Err(_) if clip.expires_at_ms > now_ms() && clip.mp4_path.is_file() => clip,
            Err(_) => continue,
        };
        latest.push(clip_summary(&clip));
        if latest.len() == count {
            break;
        }
    }
    if latest.is_empty() {
        return result("No recordings available; ask the user to record a new clip.", json!({"clips":[]}));
    }
    let mut text_lines = vec!["Call read_file on each mp4_path to read the video.".to_string()];
    for item in &latest {
        if let Some(path) = item["mp4_path"].as_str() {
            text_lines.push(path.to_string());
        }
        if let Some(events_path) = item["events_path"].as_str() {
            text_lines.push(format!("Events JSON: {events_path}"));
        }
        if let Some(keys) = item["keystrokes_summary"].as_str() {
            text_lines.push(format!("Keystrokes:\n{keys}"));
        }
    }
    result(&text_lines.join("\n"), json!({"clips":latest}))
}

fn launch() -> io::Result<()> {
    let exe = env::current_exe()?;
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg("-a").arg(exe.with_file_name("Cue.app"));
        command
    };
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new(exe.with_file_name("clipper-daemon.exe"));
        command.creation_flags(0x0000_0208);
        command
    };
    #[cfg(target_os = "linux")]
    let mut command = {
        use std::os::unix::process::CommandExt;
        let mut command = Command::new(exe.with_file_name("clipper-daemon"));
        command.process_group(0);
        command
    };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn wake() -> Value {
    #[cfg(target_os = "linux")]
    if matches!(
        clipper_core::ffmpeg::detect_display_session(),
        clipper_core::ffmpeg::DisplaySession::Wayland
    ) {
        let mut result = failure("Current session is Wayland. Screen capture requires X11.");
        result["structuredContent"] = json!({"code":"unsupported_wayland","session":"wayland"});
        return result;
    }
    if let Ok(reply) = call(IpcRequest::WakeOverlay) {
        return ipc_result(Ok(reply), "Requested capture overlay.");
    }
    if let Err(error) = launch() {
        return failure(&format!("Failed to launch capture daemon: {error}"));
    }
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(4) {
        thread::sleep(Duration::from_millis(100));
        if let Ok(reply) = call(IpcRequest::WakeOverlay) {
            return ipc_result(Ok(reply), "Requested capture overlay.");
        }
    }
    failure("Capture daemon is not ready. Please start it from a desktop session.")
}

fn ipc_result(reply: io::Result<IpcResponse>, message: &str) -> Value {
    match reply {
        Ok(IpcResponse::Ok) => result(message, json!({"ok":true})),
        Ok(IpcResponse::Purged(count)) => result(message, json!({"removed":count})),
        Ok(IpcResponse::Error { message, .. }) => failure(&message),
        Ok(_) => failure("Unexpected daemon response."),
        Err(_) => failure("Capture daemon is offline or unreachable."),
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str], meta: Value) -> Value {
    let mut tool = json!({"name":name,"description":description,"inputSchema":{
        "type":"object","properties":properties,"required":required,"additionalProperties":false}});
    if !meta.is_null() {
        tool["_meta"] = meta;
    }
    tool
}

fn tools() -> Vec<Value> {
    let app = json!({"ui":{"visibility":["app"]}});
    let id = json!({"clip_id":{"type":"string"}});
    let mut open = tool(
        "open_clipper",
        "Open the Cue recorder panel and check daemon status.",
        json!({}),
        &[],
        json!({
        "ui":{"resourceUri":URI},"com.google.antigravity/ui":{"entrypoints":[
            {"type":"aux_pane","title":"Cue"},{"type":"global","title":"Cue"}]}}),
    );
    open["title"] = json!("Cue");
    vec![
        open,
        tool(
            "get_latest_clip",
            "Get recent clip paths so you can inspect videos with read_file.",
            json!({"count":{"type":"integer","minimum":1,"maximum":5,"default":1}}),
            &[],
            Value::Null,
        ),
        tool(
            "wake_clipper_overlay",
            "Wake the native region selection overlay so the user can start recording.",
            json!({}),
            &[],
            Value::Null,
        ),
        tool(
            "app_get_state",
            "Read panel state and optionally extend the lease of an attached clip.",
            id.clone(),
            &[],
            app.clone(),
        ),
        tool(
            "app_copy_clip",
            "Copy clip files, paths, or interaction summary to the system clipboard.",
            json!({"clip_id":{"type":"string"},"mode":{"type":"string","enum":["file","path","keystrokes"]}}),
            &["clip_id", "mode"],
            app.clone(),
        ),
        tool(
            "app_open_annotator",
            "Open the post-record variable-speed review and laser annotator window.",
            id,
            &["clip_id"],
            app.clone(),
        ),
        tool(
            "app_save_clip_dialog",
            "Open the native Save As dialog for a clip.",
            json!({"clip_id":{"type":"string"}}),
            &["clip_id"],
            app.clone(),
        ),
        tool(
            "app_stop_or_cancel",
            "Stop or cancel the active recording.",
            json!({"action":{"type":"string","enum":["stop","cancel"]}}),
            &["action"],
            app.clone(),
        ),
        tool(
            "app_purge_expired",
            "Purge expired clips from the local ring cache.",
            json!({}),
            &[],
            app.clone(),
        ),
        tool(
            "app_set_language",
            "Switch the Cue UI language between English and Chinese.",
            json!({"language":{"type":"string","enum":["en","zh"]}}),
            &["language"],
            app,
        ),
    ]
}

fn call_tool(params: &Value) -> Value {
    let arguments = &params["arguments"];
    let id = arguments["clip_id"].as_str().map(str::to_owned);
    match params["name"].as_str().unwrap_or_default() {
        "open_clipper" => result("Cue", state()),
        "get_latest_clip" => latest(arguments["count"].as_u64().unwrap_or(1).clamp(1, 5) as usize),
        "wake_clipper_overlay" => wake(),
        "app_get_state" => {
            if let Some(clip_id) = id {
                match call(IpcRequest::TouchClipLease {
                    clip_id: clip_id.clone(),
                }) {
                    Ok(IpcResponse::Clip(_)) => {}
                    Err(_)
                        if cached_clips().iter().any(|clip| {
                            clip.clip_id == clip_id && clip.expires_at_ms > now_ms()
                        }) => {}
                    _ => return failure("Recording is no longer available; please capture a new clip."),
                }
            }
            result("Updated recorder state.", state())
        }
        "app_copy_clip" => match (id, arguments["mode"].as_str()) {
            (Some(clip_id), Some(mode @ ("file" | "path" | "keystrokes"))) => {
                let mode = match mode {
                    "file" => CopyMode::File,
                    "path" => CopyMode::PathText,
                    _ => CopyMode::Keystrokes,
                };
                ipc_result(call(IpcRequest::CopyClip { clip_id, mode }), "Copied.")
            }
            _ => failure("clip_id and mode are required."),
        },
        "app_open_annotator" => match id {
            Some(clip_id) => ipc_result(
                call(IpcRequest::OpenAnnotator { clip_id }),
                "Opened annotator window.",
            ),
            None => failure("clip_id is required."),
        },
        "app_save_clip_dialog" => match id {
            Some(clip_id) => ipc_result(
                call(IpcRequest::TriggerNativeSaveDialog { clip_id }),
                "Opened Save As dialog.",
            ),
            None => failure("clip_id is required."),
        },
        "app_stop_or_cancel" => match arguments["action"].as_str() {
            Some("stop") => ipc_result(call(IpcRequest::StopRecording), "Requested stop recording."),
            Some("cancel") => ipc_result(call(IpcRequest::CancelRecording), "Requested cancel recording."),
            _ => failure("action must be 'stop' or 'cancel'."),
        },
        "app_purge_expired" => ipc_result(call(IpcRequest::PurgeExpired), "Purged expired cache."),
        "app_set_language" => {
            let language = match arguments["language"].as_str() {
                Some("en") => Language::En,
                Some("zh") => Language::Zh,
                _ => return failure("Invalid language; expected 'en' or 'zh'."),
            };
            match call(IpcRequest::SetLanguage { language }) {
                Ok(IpcResponse::Ok) => result("Language updated.", state()),
                Ok(IpcResponse::Error { message, .. }) => failure(&message),
                Ok(_) => failure("Unexpected daemon response."),
                Err(_) => {
                    let Ok(path) = settings_path() else {
                        return failure("Unable to locate settings file.");
                    };
                    let mut cfg = Settings::load(&path).unwrap_or_default();
                    cfg.language = language;
                    if let Err(error) = cfg.save(&path) {
                        return failure(&format!("Failed to save language setting: {error}"));
                    }
                    result("Language updated.", state())
                }
            }
        }
        _ => failure("Unknown tool."),
    }
}

fn rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn respond(request: Value) -> Option<Value> {
    if let Value::Array(requests) = request {
        if requests.is_empty() {
            return Some(rpc_error(Value::Null, -32600, "Invalid request"));
        }
        let responses: Vec<_> = requests.into_iter().filter_map(respond).collect();
        return (!responses.is_empty()).then_some(Value::Array(responses));
    }
    let id = request.get("id").cloned();
    if request["jsonrpc"] != "2.0" || !request["method"].is_string() {
        return Some(rpc_error(id.unwrap_or_default(), -32600, "Invalid request"));
    }
    let id = id?;
    let params = &request["params"];
    let response = match request["method"].as_str().unwrap_or_default() {
        "initialize" => {
            if !env::var_os("LLM_CLIPPER_NO_AUTO_LAUNCH").is_some_and(|v| v == "1") {
                thread::spawn(|| {
                    if call(IpcRequest::Ping).is_err() {
                        let _ = launch();
                    }
                });
            }
            let requested = params["protocolVersion"].as_str().unwrap_or_default();
            let version = match requested {
                "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25" => requested,
                _ => "2025-03-26",
            };
            json!({"protocolVersion":version,"capabilities":{"tools":{},"resources":{}},"serverInfo":{"name":"llm-clipper-mcp","version":VERSION}})
        }
        "ping" => json!({}),
        "resources/list" => json!({"resources":[{"uri":URI,"name":"Cue","mimeType":MIME}]}),
        "resources/read" if params["uri"] == URI => {
            let html =
                env::var_os("LLM_CLIPPER_APP_HTML").and_then(|path| fs::read_to_string(path).ok());
            json!({"contents":[{"uri":URI,"mimeType":MIME,"text":html.as_deref().unwrap_or(HTML),"_meta":{"ui":{"prefersBorder":false}}}]})
        }
        "resources/read" => return Some(rpc_error(id, -32002, "Resource not found")),
        "tools/list" => json!({"tools":tools()}),
        "tools/call" => call_tool(params),
        _ => return Some(rpc_error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":response}))
}

fn main() -> io::Result<()> {
    let mut output = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let line = line?;
        let reply = match serde_json::from_str(&line) {
            Ok(request) => respond(request),
            Err(_) => Some(rpc_error(Value::Null, -32700, "Parse error")),
        };
        if let Some(reply) = reply {
            serde_json::to_writer(&mut output, &reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}
