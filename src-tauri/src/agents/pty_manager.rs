//! Live interactive PTY sessions backed by `portable-pty`.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};

use crate::models::agent::{PtyExitEvent, PtyOutputEvent};

#[cfg(unix)]
mod sys {
    unsafe extern "C" {
        pub fn kill(pid: i32, sig: i32) -> i32;
        pub fn setpgid(pid: i32, pgid: i32) -> i32;
    }
}

#[cfg(unix)]
const SIGKILL: i32 = 9;

/// Configure a `std::process::Command` so the child becomes its own process group leader.
#[cfg(unix)]
pub(crate) fn configure_new_process_group(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: `setpgid` is async-signal-safe and only runs in the child between fork/exec.
    unsafe {
        command.pre_exec(|| {
            if sys::setpgid(0, 0) == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        });
    }
}

#[cfg(not(unix))]
pub(crate) fn configure_new_process_group(_command: &mut std::process::Command) {}

/// Kill a child process and every descendant in its process group (best effort).
#[cfg(unix)]
pub(crate) fn terminate_process_group(pid: u32) {
    let Ok(pid_i32) = i32::try_from(pid) else {
        return;
    };
    if pid_i32 <= 0 {
        return;
    }
    // SAFETY: `kill` is a standard POSIX syscall; ESRCH and friends are ignored.
    unsafe {
        let _ = sys::kill(-pid_i32, SIGKILL);
        let _ = sys::kill(pid_i32, SIGKILL);
    }
}

#[cfg(not(unix))]
pub(crate) fn terminate_process_group(_pid: u32) {}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Request to start a new interactive PTY session.
#[derive(Debug, Clone)]
pub struct PtySpawnRequest {
    pub session_id: String,
    pub cwd: PathBuf,
    pub program: String,
    pub args: Vec<String>,
    pub cols: u16,
    pub rows: u16,
}

struct PtySession {
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    pid: Option<u32>,
}

impl PtySession {
    fn write(&self, data: &str) -> Result<(), String> {
        let mut writer = lock(&self.writer);
        writer
            .write_all(data.as_bytes())
            .map_err(|err| format!("Failed to write to PTY: {err}"))?;
        writer
            .flush()
            .map_err(|err| format!("Failed to flush PTY: {err}"))
    }

    fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        let master = lock(&self.master);
        master
            .resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|err| format!("Failed to resize PTY: {err}"))
    }

    fn terminate(&self) {
        if let Some(pid) = self.pid {
            terminate_process_group(pid);
        }
        let mut killer = lock(&self.killer);
        let _ = killer.kill();
    }
}

/// Thread-safe registry of live PTY sessions.
#[derive(Clone, Default)]
pub struct PtyManager {
    sessions: Arc<Mutex<HashMap<String, Arc<PtySession>>>>,
}

impl PtyManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn has_session(&self, session_id: &str) -> bool {
        lock(&self.sessions).contains_key(session_id)
    }

    pub fn session_count(&self) -> usize {
        lock(&self.sessions).len()
    }

    /// Spawn a command inside a new PTY and stream output/exit through callbacks.
    pub fn spawn<F, G>(
        &self,
        request: PtySpawnRequest,
        on_output: F,
        on_exit: G,
    ) -> Result<(), String>
    where
        F: Fn(PtyOutputEvent) + Send + 'static,
        G: Fn(PtyExitEvent) + Send + 'static,
    {
        if self.has_session(&request.session_id) {
            return Err(format!(
                "PTY session `{}` is already running",
                request.session_id
            ));
        }

        let pty_system = native_pty_system();
        let size = PtySize {
            rows: request.rows.max(1),
            cols: request.cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = pty_system
            .openpty(size)
            .map_err(|err| format!("Failed to open PTY: {err}"))?;

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|err| format!("Failed to clone PTY reader: {err}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|err| format!("Failed to take PTY writer: {err}"))?;

        let mut cmd = CommandBuilder::new(&request.program);
        cmd.args(request.args.iter().map(String::as_str));
        cmd.cwd(&request.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|err| format!("Failed to spawn `{}`: {err}", request.program))?;
        drop(pair.slave);

        let pid = child.process_id();
        let killer = child.clone_killer();
        let session = Arc::new(PtySession {
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            killer: Mutex::new(killer),
            pid,
        });

        {
            let mut sessions = lock(&self.sessions);
            if sessions.contains_key(&request.session_id) {
                drop(sessions);
                session.terminate();
                return Err(format!(
                    "PTY session `{}` is already running",
                    request.session_id
                ));
            }
            sessions.insert(request.session_id.clone(), Arc::clone(&session));
        }

        let session_id = request.session_id;
        let output_session_id = session_id.clone();
        let reader_handle = std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        let data = String::from_utf8_lossy(&buffer[..n]).into_owned();
                        if !data.is_empty() {
                            on_output(PtyOutputEvent {
                                session_id: output_session_id.clone(),
                                data,
                            });
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });

        let sessions = Arc::clone(&self.sessions);
        let waiter_session_id = session_id;
        std::thread::spawn(move || {
            let wait_result = {
                let mut child = child;
                child.wait()
            };
            let _ = reader_handle.join();
            let (exit_code, signal) = match wait_result {
                Ok(status) => (
                    i32::try_from(status.exit_code()).ok(),
                    status.signal().map(str::to_string),
                ),
                Err(_) => (None, None),
            };
            lock(&sessions).remove(&waiter_session_id);
            on_exit(PtyExitEvent {
                session_id: waiter_session_id,
                exit_code,
                signal,
            });
        });

        Ok(())
    }

    pub fn write(&self, session_id: &str, data: &str) -> Result<(), String> {
        let session = self.session(session_id)?;
        session.write(data)
    }

    pub fn resize(&self, session_id: &str, cols: u16, rows: u16) -> Result<(), String> {
        let session = self.session(session_id)?;
        session.resize(cols, rows)
    }

    /// Terminate a session (and all of its child processes). Unknown ids are ignored.
    pub fn kill(&self, session_id: &str) -> Result<(), String> {
        let session = lock(&self.sessions).remove(session_id);
        if let Some(session) = session {
            session.terminate();
        }
        Ok(())
    }

    fn session(&self, session_id: &str) -> Result<Arc<PtySession>, String> {
        lock(&self.sessions)
            .get(session_id)
            .cloned()
            .ok_or_else(|| format!("PTY session `{session_id}` was not found"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{self, Receiver};
    use std::time::{Duration, Instant};

    enum TestPtyEvent {
        Output(String),
        Exit(PtyExitEvent),
    }

    fn wait_for_output(
        rx: &Receiver<TestPtyEvent>,
        needle: &str,
        timeout: Duration,
    ) -> (String, Option<PtyExitEvent>) {
        let deadline = Instant::now() + timeout;
        let mut collected = String::new();
        let mut exit = None;
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(remaining.min(Duration::from_millis(100))) {
                Ok(TestPtyEvent::Output(data)) => {
                    collected.push_str(&data);
                    if collected.contains(needle) {
                        return (collected, exit);
                    }
                }
                Ok(TestPtyEvent::Exit(event)) => {
                    exit = Some(event);
                    if collected.contains(needle) {
                        return (collected, exit);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        panic!(
            "timed out waiting for output `{needle}`; collected: `{collected}`; exit: {exit:?}"
        );
    }

    fn wait_for_exit(rx: &Receiver<TestPtyEvent>, timeout: Duration) -> (String, PtyExitEvent) {
        let deadline = Instant::now() + timeout;
        let mut collected = String::new();
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(remaining.min(Duration::from_millis(100))) {
                Ok(TestPtyEvent::Output(data)) => collected.push_str(&data),
                Ok(TestPtyEvent::Exit(event)) => return (collected, event),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        panic!("timed out waiting for PTY exit; collected: `{collected}`");
    }

    #[cfg(unix)]
    #[test]
    fn pty_spawn_read_resize_exit_lifecycle() {
        let temp = tempfile::tempdir().unwrap();
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let out_tx = tx.clone();

        manager
            .spawn(
                PtySpawnRequest {
                    session_id: "lifecycle".to_string(),
                    cwd: temp.path().to_path_buf(),
                    program: "sh".to_string(),
                    args: vec!["-c".to_string(), "printf hello; sleep 0.1".to_string()],
                    cols: 80,
                    rows: 24,
                },
                move |event| {
                    let _ = out_tx.send(TestPtyEvent::Output(event.data));
                },
                move |event| {
                    let _ = tx.send(TestPtyEvent::Exit(event));
                },
            )
            .unwrap();

        assert!(manager.has_session("lifecycle"));
        manager.resize("lifecycle", 120, 40).unwrap();

        let (output, _) = wait_for_output(&rx, "hello", Duration::from_secs(3));
        assert!(output.contains("hello"));

        let (_, exit) = wait_for_exit(&rx, Duration::from_secs(3));
        assert_eq!(exit.session_id, "lifecycle");
        assert_eq!(exit.exit_code, Some(0));
        assert!(exit.signal.is_none());

        let deadline = Instant::now() + Duration::from_secs(2);
        while manager.has_session("lifecycle") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!manager.has_session("lifecycle"));
    }

    #[cfg(unix)]
    #[test]
    fn pty_write_reaches_child_process() {
        let temp = tempfile::tempdir().unwrap();
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let out_tx = tx.clone();

        manager
            .spawn(
                PtySpawnRequest {
                    session_id: "write-test".to_string(),
                    cwd: temp.path().to_path_buf(),
                    program: "sh".to_string(),
                    args: vec![
                        "-c".to_string(),
                        "IFS= read -r line; printf 'ECHO:%s' \"$line\"".to_string(),
                    ],
                    cols: 80,
                    rows: 24,
                },
                move |event| {
                    let _ = out_tx.send(TestPtyEvent::Output(event.data));
                },
                move |event| {
                    let _ = tx.send(TestPtyEvent::Exit(event));
                },
            )
            .unwrap();

        manager.write("write-test", "ping\n").unwrap();
        let (output, _) = wait_for_output(&rx, "ECHO:ping", Duration::from_secs(3));
        assert!(output.contains("ECHO:ping"));

        let (_, exit) = wait_for_exit(&rx, Duration::from_secs(3));
        assert_eq!(exit.exit_code, Some(0));
    }

    #[cfg(unix)]
    #[test]
    fn pty_kill_terminates_process_tree_without_orphans() {
        let temp = tempfile::tempdir().unwrap();
        let pid_file = temp.path().join("child.pid");
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let out_tx = tx.clone();

        manager
            .spawn(
                PtySpawnRequest {
                    session_id: "kill-test".to_string(),
                    cwd: temp.path().to_path_buf(),
                    program: "sh".to_string(),
                    args: vec![
                        "-c".to_string(),
                        "echo $$ > \"$1\"; exec sleep 30".to_string(),
                        "sh".to_string(),
                        pid_file.to_string_lossy().into_owned(),
                    ],
                    cols: 80,
                    rows: 24,
                },
                move |event| {
                    let _ = out_tx.send(TestPtyEvent::Output(event.data));
                },
                move |event| {
                    let _ = tx.send(TestPtyEvent::Exit(event));
                },
            )
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        let pid: u32 = loop {
            if let Ok(content) = std::fs::read_to_string(&pid_file) {
                if let Ok(pid) = content.trim().parse::<u32>() {
                    break pid;
                }
            }
            assert!(Instant::now() < deadline, "child pid file was not written");
            std::thread::sleep(Duration::from_millis(10));
        };

        assert!(PathBuf::from(format!("/proc/{pid}")).exists());
        manager.kill("kill-test").unwrap();
        assert!(!manager.has_session("kill-test"));

        let (_, exit) = wait_for_exit(&rx, Duration::from_secs(3));
        assert_eq!(exit.session_id, "kill-test");

        let deadline = Instant::now() + Duration::from_secs(3);
        while PathBuf::from(format!("/proc/{pid}")).exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !PathBuf::from(format!("/proc/{pid}")).exists(),
            "orphan process {pid} is still alive"
        );
    }

    #[test]
    fn unknown_session_ids_are_handled_gracefully() {
        let manager = PtyManager::new();
        assert!(manager.kill("does-not-exist").is_ok());
        assert!(manager.write("does-not-exist", "x").is_err());
        assert!(manager.resize("does-not-exist", 80, 24).is_err());
    }
}
