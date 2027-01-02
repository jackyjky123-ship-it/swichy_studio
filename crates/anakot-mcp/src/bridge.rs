//! Loopback TCP IPC bridge between the live Anakot Studio desktop window and
//! external `anakot --mcp` stdio server processes.

use anakot_core::{MotionScene, ProjectManifest, SelectedObjectRef};
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const SESSION_FILE_NAME: &str = "mcp_session.json";
const MAX_BRIDGE_LINE_BYTES: u64 = 16 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

/// Resolve the Anakot config directory (honors `ANAKOT_CONFIG_DIR`).
pub fn default_config_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("ANAKOT_CONFIG_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    dirs::config_dir()
        .map(|d| d.join("anakot"))
        .or_else(|| dirs::home_dir().map(|h| h.join(".config").join("anakot")))
        .unwrap_or_else(|| PathBuf::from(".config").join("anakot"))
}

pub fn session_file_path(config_dir: &Path) -> PathBuf {
    config_dir.join(SESSION_FILE_NAME)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpSessionInfo {
    pub version: u32,
    pub pid: u32,
    pub port: u16,
    pub token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioLiveStatus {
    pub pid: u32,
    pub port: u16,
    pub project_root: Option<String>,
    pub project_name: Option<String>,
    pub welcome_active: bool,
    pub playhead_sec: f64,
    pub is_playing: bool,
    pub follow_ai: bool,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration_sec: f64,
    pub selected_clip_ids: Vec<String>,
    pub selected_object: Option<SelectedObjectRef>,
    pub clip_count: usize,
    pub track_count: usize,
    pub motion_scene_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveProjectPayload {
    pub manifest: ProjectManifest,
    pub motion_scenes: BTreeMap<String, MotionScene>,
    pub project_root: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum StudioControlAction {
    Seek { time_sec: f64 },
    SetPlayback { playing: bool },
    SelectClips { clip_ids: Vec<String> },
    SetFollowAi { enabled: bool },
    Undo,
    Redo,
    ShowToast { message: String },
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LiveBridgeCommand {
    Ping,
    GetStudioStatus,
    GetProject,
    CommitManifest {
        manifest: ProjectManifest,
        #[serde(default)]
        toast: Option<String>,
        #[serde(default)]
        pulse_clip_ids: Vec<String>,
        #[serde(default)]
        focus_time_sec: Option<f64>,
        #[serde(default)]
        focus_label: Option<String>,
    },
    UpsertMotionScene {
        relative_path: String,
        scene: MotionScene,
    },
    OpenProject {
        project_root: String,
    },
    ControlStudio(StudioControlAction),
    NotifyActivity {
        tool_name: String,
    },
    /// Execute a registered `anakot_core::commands` command against the live studio scene.
    ExecuteCommand {
        id: String,
        params: Value,
    },
    /// Return registered `anakot_core::commands` descriptors from the live studio process.
    ListCommands,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeRequest {
    pub token: String,
    pub command: LiveBridgeCommand,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeResponse {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl BridgeResponse {
    pub fn ok(data: Value) -> Self {
        Self {
            ok: true,
            data: Some(data),
            error: None,
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(message.into()),
        }
    }
}

pub struct LiveBridgeEnvelope {
    pub command: LiveBridgeCommand,
    pub reply_tx: Sender<BridgeResponse>,
}

fn atomic_write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let tmp = path.with_extension(format!("tmp.{}", uuid::Uuid::new_v4().simple()));
    fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err.to_string());
    }
    Ok(())
}

/// Running loopback TCP bridge owned by the Anakot Studio GUI process.
pub struct LiveBridgeServer {
    port: u16,
    token: String,
    config_dir: PathBuf,
    rx: Receiver<LiveBridgeEnvelope>,
    shutdown: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl LiveBridgeServer {
    pub fn start(
        config_dir: PathBuf,
        project_root: Option<PathBuf>,
        project_name: Option<String>,
    ) -> Result<Self, String> {
        let listener =
            TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("MCP bind failed: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("MCP local_addr failed: {e}"))?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("MCP nonblocking failed: {e}"))?;

        let token = uuid::Uuid::new_v4().simple().to_string();
        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));

        let server = Self {
            port,
            token: token.clone(),
            config_dir: config_dir.clone(),
            rx,
            shutdown: Arc::clone(&shutdown),
            accept_thread: None,
        };
        server.write_session_file(project_root.as_deref(), project_name.as_deref())?;

        let thread_token = token;
        let thread_shutdown = shutdown;
        let handle = thread::Builder::new()
            .name("anakot-mcp-bridge".to_string())
            .spawn(move || {
                accept_loop(listener, thread_token, tx, thread_shutdown);
            })
            .map_err(|e| format!("Failed to spawn MCP bridge thread: {e}"))?;

        let mut server = server;
        server.accept_thread = Some(handle);
        Ok(server)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn try_recv(&self) -> Option<LiveBridgeEnvelope> {
        self.rx.try_recv().ok()
    }

    pub fn update_session_project(&self, project_root: Option<&Path>, project_name: Option<&str>) {
        let _ = self.write_session_file(project_root, project_name);
    }

    fn write_session_file(
        &self,
        project_root: Option<&Path>,
        project_name: Option<&str>,
    ) -> Result<(), String> {
        let info = McpSessionInfo {
            version: 1,
            pid: std::process::id(),
            port: self.port,
            token: self.token.clone(),
            project_root: project_root.map(|p| p.to_string_lossy().into_owned()),
            project_name: project_name.map(str::to_string),
            updated_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
        };
        atomic_write_json(&session_file_path(&self.config_dir), &info)
    }

    pub fn shutdown(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        let path = session_file_path(&self.config_dir);
        if let Ok(bytes) = fs::read(&path) {
            if let Ok(existing) = serde_json::from_slice::<McpSessionInfo>(&bytes) {
                if existing.token == self.token {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
}

impl Drop for LiveBridgeServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn accept_loop(
    listener: TcpListener,
    token: String,
    tx: Sender<LiveBridgeEnvelope>,
    shutdown: Arc<AtomicBool>,
) {
    while !shutdown.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _addr)) => {
                let _ = stream.set_nonblocking(false);
                let conn_token = token.clone();
                let conn_tx = tx.clone();
                let _ = thread::Builder::new()
                    .name("anakot-mcp-conn".to_string())
                    .spawn(move || handle_connection(stream, &conn_token, conn_tx));
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn write_response(stream: &mut TcpStream, resp: &BridgeResponse) {
    if let Ok(mut encoded) = serde_json::to_string(resp) {
        encoded.push('\n');
        let _ = stream.write_all(encoded.as_bytes());
        let _ = stream.flush();
    }
}

fn handle_connection(mut stream: TcpStream, expected_token: &str, tx: Sender<LiveBridgeEnvelope>) {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned.take(MAX_BRIDGE_LINE_BYTES));
    let mut line = String::new();
    let Ok(n) = reader.read_line(&mut line) else {
        return;
    };
    if n == 0 {
        return;
    }

    let request: BridgeRequest = match serde_json::from_str(line.trim()) {
        Ok(req) => req,
        Err(err) => {
            write_response(&mut stream, &BridgeResponse::err(format!("Bad request: {err}")));
            return;
        }
    };

    if request.token != expected_token {
        write_response(&mut stream, &BridgeResponse::err("Unauthorized MCP bridge token"));
        let _ = stream.shutdown(Shutdown::Both);
        return;
    }

    if matches!(request.command, LiveBridgeCommand::Ping) {
        write_response(
            &mut stream,
            &BridgeResponse::ok(serde_json::json!({ "ok": true, "pid": std::process::id() })),
        );
        return;
    }

    let (reply_tx, reply_rx) = mpsc::channel();
    if tx
        .send(LiveBridgeEnvelope {
            command: request.command,
            reply_tx,
        })
        .is_err()
    {
        write_response(&mut stream, &BridgeResponse::err("Studio bridge closed"));
        return;
    }

    match reply_rx.recv_timeout(REPLY_TIMEOUT) {
        Ok(resp) => write_response(&mut stream, &resp),
        Err(_) => write_response(
            &mut stream,
            &BridgeResponse::err("Timed out waiting for Anakot Studio UI"),
        ),
    }
}

/// Client used by `anakot --mcp` to talk to a running Anakot Studio window.
#[derive(Debug, Clone)]
pub struct LiveBridgeClient {
    pub port: u16,
    pub token: String,
    pub session: McpSessionInfo,
}

impl LiveBridgeClient {
    pub fn connect_from_config_dir(config_dir: &Path) -> Option<Self> {
        let bytes = fs::read(session_file_path(config_dir)).ok()?;
        let session: McpSessionInfo = serde_json::from_slice(&bytes).ok()?;
        if session.port == 0 || session.token.trim().is_empty() {
            return None;
        }
        Some(Self {
            port: session.port,
            token: session.token.clone(),
            session,
        })
    }

    pub fn call(&self, command: LiveBridgeCommand) -> Result<Value, String> {
        let addr: SocketAddr = ([127, 0, 0, 1], self.port).into();
        let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)
            .map_err(|e| format!("Could not connect to live Anakot Studio on 127.0.0.1:{}: {e}", self.port))?;
        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

        let req = BridgeRequest {
            token: self.token.clone(),
            command,
        };
        let mut payload = serde_json::to_string(&req).map_err(|e| e.to_string())?;
        payload.push('\n');
        stream
            .write_all(payload.as_bytes())
            .map_err(|e| format!("Bridge write failed: {e}"))?;
        stream
            .flush()
            .map_err(|e| format!("Bridge flush failed: {e}"))?;

        let mut reader = BufReader::new(stream.take(MAX_BRIDGE_LINE_BYTES));
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("Bridge read failed: {e}"))?;
        if n == 0 {
            return Err("Bridge closed connection without responding".to_string());
        }
        let resp: BridgeResponse =
            serde_json::from_str(line.trim()).map_err(|e| format!("Invalid bridge reply: {e}"))?;
        if resp.ok {
            Ok(resp.data.unwrap_or(Value::Null))
        } else {
            Err(resp.error.unwrap_or_else(|| "Unknown bridge error".to_string()))
        }
    }

    pub fn is_alive(&self) -> bool {
        self.call(LiveBridgeCommand::Ping).is_ok()
    }
}

pub fn read_session_info(config_dir: &Path) -> Option<McpSessionInfo> {
    let bytes = fs::read(session_file_path(config_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}
