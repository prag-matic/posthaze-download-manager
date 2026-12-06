//! Chrome/Edge Native Messaging host (`posthaze-cli native-host` or direct `chrome-extension://` invocation).
//!
//! Reads length-prefixed JSON messages (4-byte little-endian `u32` + UTF-8 JSON)
//! from `stdin`, forwards download requests to a running `posthaze-ui` instance over
//! `\\.\pipe\posthaze-browser-bridge`, or falls back to enqueuing directly into
//! `posthaze-engine` when the desktop UI is closed (unless `requireUi` is set).

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use posthaze_engine::{DownloadEngine, DownloadRequest};
use serde::{Deserialize, Serialize};

/// Windows Named Pipe path shared with `posthaze-ui`.
#[cfg(all(windows, debug_assertions))]
const PIPE_NAME: &str = r"\\.\pipe\posthaze-browser-bridge-dev";
#[cfg(all(windows, not(debug_assertions)))]
const PIPE_NAME: &str = r"\\.\pipe\posthaze-browser-bridge";

/// Maximum accepted Native Messaging frame size (1 MiB, matching Chrome's limit).
const MAX_FRAME_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct NativeRequest {
    #[serde(rename = "type", default = "default_req_type")]
    pub kind: String,
    #[serde(default)]
    pub url: String,
    #[serde(rename = "originalUrl", default)]
    pub original_url: Option<String>,
    #[serde(rename = "sourcePageUrl", default)]
    pub source_page_url: Option<String>,
    #[serde(rename = "requireUi", default)]
    pub require_ui: bool,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(rename = "totalBytes", default)]
    pub total_bytes: Option<u64>,
    #[serde(rename = "singleStream", default)]
    pub single_stream: bool,
    #[serde(rename = "skipProbe", default)]
    pub skip_probe: bool,
}

fn default_req_type() -> String {
    "enqueue".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct NativeResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl NativeResponse {
    fn success(mode: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            ok: true,
            mode: Some(mode.into()),
            message: Some(message.into()),
            error: None,
        }
    }

    fn failure(error: impl Into<String>) -> Self {
        Self {
            ok: false,
            mode: None,
            message: None,
            error: Some(error.into()),
        }
    }

    fn failure_with_mode(mode: impl Into<String>, error: impl Into<String>) -> Self {
        Self {
            ok: false,
            mode: Some(mode.into()),
            message: None,
            error: Some(error.into()),
        }
    }
}

/// Reads one length-prefixed JSON frame from `reader`. Returns `Ok(None)` on clean EOF.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Option<Vec<u8>>, String> {
    let mut len_buf = [0_u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(format!("failed reading frame header: {err}")),
    }

    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(format!("invalid native messaging frame length: {len}"));
    }

    let mut payload = vec![0_u8; len];
    reader
        .read_exact(&mut payload)
        .map_err(|err| format!("failed reading frame payload: {err}"))?;
    Ok(Some(payload))
}

/// Writes one length-prefixed JSON frame to `writer`.
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> Result<(), String> {
    let len = u32::try_from(payload.len())
        .map_err(|_| "native messaging response exceeds u32 length".to_string())?;
    writer
        .write_all(&len.to_le_bytes())
        .and_then(|()| writer.write_all(payload))
        .and_then(|()| writer.flush())
        .map_err(|err| format!("failed writing native messaging frame: {err}"))
}

pub async fn run_native_host(db_path: PathBuf) -> ExitCode {
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();

    let payload = match read_frame(&mut stdin) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return ExitCode::SUCCESS,
        Err(err) => {
            return match send_response(&mut stdout, &NativeResponse::failure(err)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(write_err) => {
                    eprintln!("{write_err}");
                    ExitCode::FAILURE
                }
            };
        }
    };

    let req: NativeRequest = match serde_json::from_slice(&payload) {
        Ok(parsed) => parsed,
        Err(err) => {
            return match send_response(
                &mut stdout,
                &NativeResponse::failure(format!("invalid JSON request: {err}")),
            ) {
                Ok(()) => ExitCode::SUCCESS,
                Err(write_err) => {
                    eprintln!("{write_err}");
                    ExitCode::FAILURE
                }
            };
        }
    };

    let resp = handle_request(req, &db_path).await;
    if let Err(err) = send_response(&mut stdout, &resp) {
        eprintln!("{err}");
        return ExitCode::FAILURE;
    }

    // Always exit cleanly once a JSON frame has been flushed so Chromium delivers `{ ok: false }`
    // instead of aborting `sendNativeMessage` with "Native host has exited.".
    ExitCode::SUCCESS
}

fn send_response<W: Write>(writer: &mut W, resp: &NativeResponse) -> Result<(), String> {
    let bytes = serde_json::to_vec(resp).map_err(|err| format!("failed encoding JSON: {err}"))?;
    write_frame(writer, &bytes)
}

async fn handle_request(req: NativeRequest, db_path: &PathBuf) -> NativeResponse {
    #[cfg(windows)]
    let pipe_name = PIPE_NAME;
    #[cfg(unix)]
    let socket_path = unix_socket_path();
    #[cfg(unix)]
    let pipe_name = socket_path.to_str().unwrap_or("");
    #[cfg(not(any(windows, unix)))]
    let pipe_name = "";
    handle_request_with_pipe(req, db_path, pipe_name).await
}

#[cfg(unix)]
fn unix_socket_path() -> PathBuf {
    let filename = if cfg!(debug_assertions) {
        "posthaze-browser-bridge-dev.sock"
    } else {
        "posthaze-browser-bridge.sock"
    };
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR")
        && !runtime_dir.is_empty()
    {
        return PathBuf::from(runtime_dir).join(filename);
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    let sanitized: String = user
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let suffix = if cfg!(debug_assertions) { "-dev" } else { "" };
    std::env::temp_dir().join(format!("posthaze-browser-bridge-{sanitized}{suffix}.sock"))
}

async fn handle_request_with_pipe(
    req: NativeRequest,
    db_path: &PathBuf,
    pipe_name: &str,
) -> NativeResponse {
    if req.kind == "ping" {
        return match try_forward_to_ui(&req, pipe_name).await {
            Ok(resp) => resp,
            Err(_) => NativeResponse::success("host-only", "Native host ready (UI not running)"),
        };
    }

    if req.kind == "show" {
        if let Ok(resp) = try_forward_to_ui(&req, pipe_name).await {
            return resp;
        }
        return launch_ui_process();
    }

    if !req.url.starts_with("http://") && !req.url.starts_with("https://") {
        return NativeResponse::failure("Only http:// and https:// URLs are supported.");
    }

    if let Ok(resp) = try_forward_to_ui(&req, pipe_name).await {
        return resp;
    }

    if req.require_ui {
        return NativeResponse::failure_with_mode("ui-offline", "Posthaze UI is not running");
    }

    // Fallback: stage into posthaze-engine as Paused when UI is not running.
    match DownloadEngine::open(db_path).await {
        Ok(engine) => {
            let settings = engine.get_settings().await.unwrap_or_default();
            let mut download_req =
                DownloadRequest::new(req.url.clone(), settings.default_output_dir.clone());
            if let Some(name) = req.filename.filter(|s| !s.trim().is_empty())
                && let Some(base) = std::path::Path::new(&name).file_name()
            {
                download_req.output_path = Some(settings.default_output_dir.join(base));
            }
            if !req.headers.is_empty() {
                download_req.headers = req.headers;
            }
            if req.total_bytes.is_some_and(|b| b > 0) {
                download_req.known_content_length = req.total_bytes;
            }
            if req.single_stream || req.skip_probe {
                download_req.max_workers = 1;
            }
            download_req.skip_probe = req.skip_probe;
            match engine.enqueue_paused(download_req).await {
                Ok(id) => NativeResponse::success(
                    "queued-headless",
                    format!("Staged download {} in state.db (UI closed)", id.as_str()),
                ),
                Err(err) => NativeResponse::failure(format!("engine enqueue failed: {err}")),
            }
        }
        Err(err) => NativeResponse::failure(format!("failed opening engine database: {err}")),
    }
}

#[cfg(windows)]
fn grant_foreground_to_pid(pid: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

    if pid != 0 {
        // SAFETY: `AllowSetForegroundWindow` accepts any non-zero Win32 process ID safely.
        unsafe {
            AllowSetForegroundWindow(pid);
        }
    }
}

#[cfg(windows)]
fn grant_foreground_to_pipe_server(client: &tokio::net::windows::named_pipe::NamedPipeClient) {
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;

    let mut server_pid: u32 = 0;
    // SAFETY: `client.as_raw_handle()` is a valid connected named pipe handle and `server_pid`
    // is a valid stack out-pointer.
    let ok = unsafe { GetNamedPipeServerProcessId(client.as_raw_handle(), &mut server_pid) };
    if ok != 0 {
        grant_foreground_to_pid(server_pid);
    }
}

#[cfg(windows)]
async fn try_forward_to_ui(req: &NativeRequest, pipe_name: &str) -> Result<NativeResponse, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::windows::named_pipe::ClientOptions;

    let mut client = ClientOptions::new()
        .open(pipe_name)
        .map_err(|err| format!("pipe connect failed: {err}"))?;

    // Grant foreground activation before sending the command so Pre-Flight / MainWindow
    // can reliably rise above Chrome when the UI receives it.
    if req.kind != "ping" {
        grant_foreground_to_pipe_server(&client);
    }

    let mut line = serde_json::to_vec(req).map_err(|err| err.to_string())?;
    line.push(b'\n');
    client
        .write_all(&line)
        .await
        .map_err(|err| format!("pipe write failed: {err}"))?;
    client
        .flush()
        .await
        .map_err(|err| format!("pipe flush failed: {err}"))?;

    let mut reader = BufReader::new(client);
    let mut resp_line = String::new();
    reader
        .read_line(&mut resp_line)
        .await
        .map_err(|err| format!("pipe read failed: {err}"))?;

    serde_json::from_str::<NativeResponse>(resp_line.trim())
        .map_err(|err| format!("invalid pipe response: {err}"))
}

#[cfg(unix)]
async fn try_forward_to_ui(req: &NativeRequest, pipe_name: &str) -> Result<NativeResponse, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixStream;

    let mut client = UnixStream::connect(pipe_name)
        .await
        .map_err(|err| format!("socket connect failed: {err}"))?;

    let mut line = serde_json::to_vec(req).map_err(|err| err.to_string())?;
    line.push(b'\n');
    client
        .write_all(&line)
        .await
        .map_err(|err| format!("socket write failed: {err}"))?;
    client
        .flush()
        .await
        .map_err(|err| format!("socket flush failed: {err}"))?;

    let mut reader = BufReader::new(client);
    let mut resp_line = String::new();
    reader
        .read_line(&mut resp_line)
        .await
        .map_err(|err| format!("socket read failed: {err}"))?;

    serde_json::from_str::<NativeResponse>(resp_line.trim())
        .map_err(|err| format!("invalid socket response: {err}"))
}

#[cfg(not(any(windows, unix)))]
async fn try_forward_to_ui(_req: &NativeRequest, _pipe_name: &str) -> Result<NativeResponse, String> {
    Err("IPC bridge is not supported on this platform".to_string())
}

fn spawn_ui_detached(ui_exe: &std::path::Path) -> io::Result<std::process::Child> {
    let make_cmd = || {
        let mut cmd = std::process::Command::new(ui_exe);
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        cmd
    };

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

        let base_flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
        // Break away from Chromium's Native Messaging Job Object when permitted so exiting
        // `posthaze-cli` does not terminate the newly launched desktop UI; fall back if denied.
        if let Ok(child) = make_cmd()
            .creation_flags(base_flags | CREATE_BREAKAWAY_FROM_JOB)
            .spawn()
        {
            return Ok(child);
        }
        make_cmd().creation_flags(base_flags).spawn()
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        make_cmd().process_group(0).spawn()
    }

    #[cfg(not(any(windows, unix)))]
    {
        make_cmd().spawn()
    }
}

fn launch_ui_process() -> NativeResponse {
    let ui_name = if cfg!(windows) {
        "posthaze-ui.exe"
    } else {
        "posthaze-ui"
    };
    let Ok(current) = std::env::current_exe() else {
        return NativeResponse::failure("Could not resolve posthaze-cli path");
    };
    let Some(dir) = current.parent() else {
        return NativeResponse::failure("Executable has no parent directory");
    };
    let ui_exe = dir.join(ui_name);
    if !ui_exe.is_file() {
        return NativeResponse::failure(format!("{} not found", ui_exe.display()));
    }
    match spawn_ui_detached(&ui_exe) {
        Ok(_child) => {
            #[cfg(windows)]
            grant_foreground_to_pid(_child.id());
            NativeResponse::success("launched", "Launched Posthaze UI")
        }
        Err(err) => NativeResponse::failure(format!("Failed to launch Posthaze UI: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn round_trips_length_prefixed_native_messaging_frames() {
        let req = NativeRequest {
            kind: "enqueue".to_string(),
            url: "https://example.com/archive.zip".to_string(),
            original_url: Some("https://short.example/dl".to_string()),
            source_page_url: Some("https://example.com/files".to_string()),
            require_ui: true,
            filename: Some("archive.zip".to_string()),
            headers: vec![("Referer".to_string(), "https://example.com/".to_string())],
            total_bytes: Some(1024),
            single_stream: true,
            skip_probe: true,
        };
        let encoded = serde_json::to_vec(&req).unwrap();

        let mut buf = Vec::new();
        write_frame(&mut buf, &encoded).unwrap();
        assert_eq!(&buf[..4], &(encoded.len() as u32).to_le_bytes());

        let mut cursor = Cursor::new(buf);
        let decoded_bytes = read_frame(&mut cursor).unwrap().unwrap();
        let decoded: NativeRequest = serde_json::from_slice(&decoded_bytes).unwrap();
        assert_eq!(decoded, req);
        assert_eq!(read_frame(&mut cursor).unwrap(), None);
    }

    #[test]
    fn rejects_empty_or_oversized_native_frames() {
        let mut zero_cursor = Cursor::new(0_u32.to_le_bytes().to_vec());
        assert!(read_frame(&mut zero_cursor).is_err());

        let mut huge_cursor = Cursor::new(((MAX_FRAME_BYTES as u32) + 1).to_le_bytes().to_vec());
        assert!(read_frame(&mut huge_cursor).is_err());
    }

    #[test]
    fn parses_show_and_require_ui_native_requests() {
        let decoded: NativeRequest = serde_json::from_str(r#"{"type":"show"}"#).unwrap();
        assert_eq!(decoded.kind, "show");
        assert!(!decoded.require_ui);

        let ui_req: NativeRequest =
            serde_json::from_str(r#"{"type":"enqueue","url":"https://a.example/f.bin","requireUi":true}"#)
                .unwrap();
        assert!(ui_req.require_ui);
    }

    #[tokio::test]
    async fn require_ui_returns_ui_offline_without_touching_database() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("state.db");
        let req = NativeRequest {
            kind: "enqueue".to_string(),
            url: "https://example.com/archive.zip".to_string(),
            original_url: None,
            source_page_url: None,
            require_ui: true,
            filename: None,
            headers: Vec::new(),
            total_bytes: None,
            single_stream: false,
            skip_probe: false,
        };
        let resp =
            handle_request_with_pipe(req, &db_path, r"\\.\pipe\posthaze-nonexistent-test-pipe")
                .await;
        assert!(!resp.ok);
        assert_eq!(resp.mode.as_deref(), Some("ui-offline"));
        assert!(!db_path.exists());
    }
}
