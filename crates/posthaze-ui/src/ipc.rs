//! Windows Named Pipe IPC bridge for browser extension Native Messaging handoff.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

/// Windows Named Pipe path listened on by `posthaze-ui`.
#[cfg(all(windows, debug_assertions))]
const PIPE_NAME: &str = r"\\.\pipe\posthaze-browser-bridge-dev";
/// Windows Named Pipe path listened on by `posthaze-ui`.
#[cfg(all(windows, not(debug_assertions)))]
const PIPE_NAME: &str = r"\\.\pipe\posthaze-browser-bridge";

/// Download handoff payload forwarded from `posthaze-cli native-host`.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct BrowserDownloadRequest {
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

/// JSON acknowledgement returned to `posthaze-cli native-host`.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct PipeResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl PipeResponse {
    fn success(mode: &str, message: impl Into<String>) -> Self {
        Self {
            ok: true,
            mode: Some(mode.to_string()),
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
}

/// Validated command received over the single-instance Windows Named Pipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipeCommand {
    /// Forward a browser-captured URL and headers to a new `Pre-Flight` window.
    Enqueue(BrowserDownloadRequest),
    /// Restore and activate the running primary main window.
    ShowMainWindow,
}

/// Serializes a single-instance `ShowMainWindow` wake command as newline-delimited JSON.
pub fn serialize_show_main_window() -> String {
    "{\"type\":\"show\"}\n".to_string()
}

/// Checks if a primary `posthaze-ui` instance is already listening on the named pipe.
///
/// When `wake_main_window` is `true`, sends `ShowMainWindow` to restore and focus the running
/// window; otherwise sends `ping`. Returns `true` if the running instance acknowledged.
#[cfg(windows)]
pub fn try_connect_existing_instance(wake_main_window: bool) -> bool {
    use std::io::{BufRead as _, BufReader, Write as _};

    let Ok(mut pipe) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(PIPE_NAME)
    else {
        return false;
    };
    let payload = if wake_main_window {
        serialize_show_main_window()
    } else {
        "{\"type\":\"ping\"}\n".to_string()
    };
    if pipe.write_all(payload.as_bytes()).is_err() {
        return false;
    }
    let _ = pipe.flush();
    let mut ack = String::new();
    let _ = BufReader::new(pipe).read_line(&mut ack);
    true
}

/// Unix Domain Socket path listened on by `posthaze-ui`.
#[cfg(unix)]
fn unix_socket_path() -> std::path::PathBuf {
    let filename = if cfg!(debug_assertions) {
        "posthaze-browser-bridge-dev.sock"
    } else {
        "posthaze-browser-bridge.sock"
    };
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR")
        && !runtime_dir.is_empty()
    {
        return std::path::PathBuf::from(runtime_dir).join(filename);
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    let sanitized: String = user
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let suffix = if cfg!(debug_assertions) { "-dev" } else { "" };
    std::env::temp_dir().join(format!("posthaze-browser-bridge-{sanitized}{suffix}.sock"))
}

/// Checks if a primary `posthaze-ui` instance is already listening on the Unix socket.
///
/// When `wake_main_window` is `true`, sends `ShowMainWindow` to restore and focus the running
/// window; otherwise sends `ping`. Returns `true` if the running instance acknowledged.
#[cfg(unix)]
pub fn try_connect_existing_instance(wake_main_window: bool) -> bool {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::os::unix::net::UnixStream;

    let path = unix_socket_path();
    let Ok(mut stream) = UnixStream::connect(&path) else {
        return false;
    };
    let payload = if wake_main_window {
        serialize_show_main_window()
    } else {
        "{\"type\":\"ping\"}\n".to_string()
    };
    if stream.write_all(payload.as_bytes()).is_err() {
        return false;
    }
    let _ = stream.flush();
    let mut ack = String::new();
    let _ = BufReader::new(stream).read_line(&mut ack);
    true
}

/// Checks if a primary `posthaze-ui` instance is already listening (no-op on unsupported targets).
#[cfg(not(any(windows, unix)))]
pub fn try_connect_existing_instance(_wake_main_window: bool) -> bool {
    false
}

/// Validates and parses one newline-delimited JSON IPC message into a [`PipeCommand`].
pub fn parse_pipe_command(line: &str) -> Result<Option<PipeCommand>, String> {
    let req: BrowserDownloadRequest =
        serde_json::from_str(line.trim()).map_err(|err| format!("invalid JSON: {err}"))?;
    match req.kind.as_str() {
        "ping" => Ok(None),
        "show" => Ok(Some(PipeCommand::ShowMainWindow)),
        _ => {
            if !req.url.starts_with("http://") && !req.url.starts_with("https://") {
                return Err("Only http:// and https:// URLs are supported.".to_string());
            }
            Ok(Some(PipeCommand::Enqueue(req)))
        }
    }
}

async fn handle_ipc_connection<S>(stream: S, tx: mpsc::UnboundedSender<PipeCommand>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).await.is_ok() && !line.trim().is_empty() {
        let resp = match parse_pipe_command(&line) {
            Ok(None) => PipeResponse::success("pong", "Posthaze UI is running"),
            Ok(Some(PipeCommand::ShowMainWindow)) => {
                if tx.send(PipeCommand::ShowMainWindow).is_ok() {
                    PipeResponse::success("show", "Restoring Posthaze UI")
                } else {
                    PipeResponse::failure("Posthaze UI receiver closed")
                }
            }
            Ok(Some(PipeCommand::Enqueue(req))) => {
                let url = req.url.clone();
                if tx.send(PipeCommand::Enqueue(req)).is_ok() {
                    PipeResponse::success("preflight", format!("Sent to Posthaze UI: {url}"))
                } else {
                    PipeResponse::failure("Posthaze UI receiver closed")
                }
            }
            Err(err) => PipeResponse::failure(err),
        };
        if let Ok(mut bytes) = serde_json::to_vec(&resp) {
            bytes.push(b'\n');
            let mut stream = reader.into_inner();
            let _ = stream.write_all(&bytes).await;
            let _ = stream.flush().await;
        }
    }
}

/// Starts the background Named Pipe server on `runtime` and returns incoming IPC commands.
#[cfg(windows)]
pub fn start_named_pipe_server(runtime: &Arc<Runtime>) -> mpsc::UnboundedReceiver<PipeCommand> {
    use tokio::net::windows::named_pipe::ServerOptions;

    let (tx, rx) = mpsc::unbounded_channel();

    runtime.spawn(async move {
        let Ok(mut server) = ServerOptions::new()
            .first_pipe_instance(true)
            .create(PIPE_NAME)
        else {
            return;
        };

        loop {
            if server.connect().await.is_err() {
                break;
            }
            let connected = server;
            let next_server = ServerOptions::new().create(PIPE_NAME);
            let tx = tx.clone();

            tokio::spawn(handle_ipc_connection(connected, tx));

            match next_server {
                Ok(s) => server = s,
                Err(_) => break,
            }
        }
    });

    rx
}

/// Starts the background Unix Domain Socket IPC server on `runtime` and returns incoming commands.
#[cfg(unix)]
pub fn start_named_pipe_server(runtime: &Arc<Runtime>) -> mpsc::UnboundedReceiver<PipeCommand> {
    use std::os::unix::fs::PermissionsExt as _;
    use tokio::net::UnixListener;

    let (tx, rx) = mpsc::unbounded_channel();

    runtime.spawn(async move {
        let path = unix_socket_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if path.exists() {
            // Only remove a stale socket if no live instance answers on it.
            if std::os::unix::net::UnixStream::connect(&path).is_ok() {
                return;
            }
            let _ = std::fs::remove_file(&path);
        }
        let Ok(listener) = UnixListener::bind(&path) else {
            return;
        };
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));

        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(handle_ipc_connection(stream, tx.clone()));
        }
    });

    rx
}

#[cfg(not(any(windows, unix)))]
pub fn start_named_pipe_server(_runtime: &Arc<Runtime>) -> mpsc::UnboundedReceiver<PipeCommand> {
    let (_tx, rx) = mpsc::unbounded_channel();
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ping_and_enqueue_and_rejects_non_http() {
        assert_eq!(parse_pipe_command(r#"{"type":"ping"}"#).unwrap(), None);

        let Some(PipeCommand::Enqueue(req)) = parse_pipe_command(
            r#"{"type":"enqueue","url":"https://example.com/a.zip","originalUrl":"https://short.example/a","sourcePageUrl":"https://example.com/list","requireUi":true,"headers":[["Cookie","a=1"]],"totalBytes":4096,"singleStream":true,"skipProbe":true}"#,
        )
        .unwrap() else {
            panic!("expected Enqueue command");
        };
        assert_eq!(req.url, "https://example.com/a.zip");
        assert_eq!(req.original_url.as_deref(), Some("https://short.example/a"));
        assert_eq!(req.source_page_url.as_deref(), Some("https://example.com/list"));
        assert!(req.require_ui);
        assert_eq!(req.headers, vec![("Cookie".to_string(), "a=1".to_string())]);
        assert_eq!(req.total_bytes, Some(4096));
        assert!(req.single_stream);
        assert!(req.skip_probe);

        assert!(parse_pipe_command(r#"{"type":"enqueue","url":"ftp://example.com/a.zip"}"#).is_err());
        assert!(parse_pipe_command("not json").is_err());
    }

    #[test]
    fn parses_and_serializes_show_main_window_command() {
        let serialized = serialize_show_main_window();
        let parsed = parse_pipe_command(&serialized).expect("valid show command");
        assert_eq!(parsed, Some(PipeCommand::ShowMainWindow));
        assert_eq!(parse_pipe_command(r#"{"type":"ping"}"#).unwrap(), None);
    }
}
