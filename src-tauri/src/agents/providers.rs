//! AI coding agent provider metadata, CLI adapters and binary auto-detection.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::models::agent::{AiProviderId, AiProviderInfo};

/// Stable provider order used by detection results and the UI.
pub const PROVIDER_ORDER: [AiProviderId; 4] = [
    AiProviderId::Claude,
    AiProviderId::Codex,
    AiProviderId::Agy,
    AiProviderId::OpenCode,
];

const VERSION_PROBE_TIMEOUT: Duration = Duration::from_millis(600);
const AUTH_PROBE_TIMEOUT: Duration = Duration::from_millis(1200);

pub fn provider_ids() -> [AiProviderId; 4] {
    PROVIDER_ORDER
}

pub fn provider_key(id: AiProviderId) -> &'static str {
    match id {
        AiProviderId::Claude => "claude",
        AiProviderId::Codex => "codex",
        AiProviderId::Agy => "agy",
        AiProviderId::OpenCode => "opencode",
    }
}

pub fn display_name(id: AiProviderId) -> &'static str {
    match id {
        AiProviderId::Claude => "Claude Code",
        AiProviderId::Codex => "Codex",
        AiProviderId::Agy => "Antigravity",
        AiProviderId::OpenCode => "OpenCode",
    }
}

pub fn binary_name(id: AiProviderId) -> &'static str {
    match id {
        AiProviderId::Claude => "claude",
        AiProviderId::Codex => "codex",
        AiProviderId::Agy => "agy",
        AiProviderId::OpenCode => "opencode",
    }
}

pub fn install_hint(id: AiProviderId) -> &'static str {
    match id {
        AiProviderId::Claude => "Install Claude Code CLI and ensure `claude` is on PATH.",
        AiProviderId::Codex => "Install OpenAI Codex CLI (`npm i -g @openai/codex`).",
        AiProviderId::Agy => "Install Antigravity CLI and ensure `agy` is on PATH.",
        AiProviderId::OpenCode => "Install OpenCode CLI and ensure `opencode` is on PATH.",
    }
}

/// Exact verified prompt-mode flags for each provider CLI.
pub fn build_prompt_args(id: AiProviderId, prompt: &str) -> Vec<String> {
    match id {
        AiProviderId::Claude => vec![
            "-p".to_string(),
            prompt.to_string(),
            "--output-format".to_string(),
            "stream-json".to_string(),
            "--verbose".to_string(),
            "--permission-mode".to_string(),
            "acceptEdits".to_string(),
        ],
        AiProviderId::Agy => vec![
            "--output-format".to_string(),
            "stream-json".to_string(),
            "--mode".to_string(),
            "accept-edits".to_string(),
            format!("--print={prompt}"),
        ],
        AiProviderId::OpenCode => vec![
            "run".to_string(),
            "--format".to_string(),
            "json".to_string(),
            "--auto".to_string(),
            prompt.to_string(),
        ],
        AiProviderId::Codex => vec![
            "exec".to_string(),
            "--json".to_string(),
            prompt.to_string(),
        ],
    }
}

/// Interactive PTY mode launches the provider binary directly (no prompt args).
pub fn build_interactive_args(_id: AiProviderId) -> Vec<String> {
    Vec::new()
}

fn resolve_custom_path(custom: &str) -> Option<PathBuf> {
    let trimmed = custom.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = PathBuf::from(trimmed);
    if candidate.is_file() {
        return Some(candidate);
    }
    which::which(trimmed).ok()
}

/// Resolve an executable for a provider, honoring an optional custom binary override.
pub fn resolve_binary(id: AiProviderId, custom_binary_path: Option<&str>) -> Result<PathBuf, String> {
    if let Some(custom) = custom_binary_path {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            if let Some(path) = resolve_custom_path(trimmed) {
                return Ok(path);
            }
            return Err(format!(
                "Custom binary for {} was not found at `{}`. {}",
                display_name(id),
                trimmed,
                install_hint(id)
            ));
        }
    }

    match which::which(binary_name(id)) {
        Ok(path) => Ok(path),
        Err(_) => Err(format!(
            "{} CLI (`{}`) was not found on PATH. {}",
            display_name(id),
            binary_name(id),
            install_hint(id)
        )),
    }
}

/// Detect all providers in stable order without ever panicking on missing binaries.
pub fn detect_providers(custom_paths: Option<&HashMap<String, String>>) -> Vec<AiProviderInfo> {
    PROVIDER_ORDER
        .iter()
        .map(|&id| detect_provider(id, custom_paths))
        .collect()
}

fn custom_path_for(
    id: AiProviderId,
    custom_paths: Option<&HashMap<String, String>>,
) -> Option<String> {
    let map = custom_paths?;
    let key = provider_key(id);
    let direct = map
        .get(key)
        .or_else(|| map.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v));
    direct
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn detect_provider(
    id: AiProviderId,
    custom_paths: Option<&HashMap<String, String>>,
) -> AiProviderInfo {
    let custom = custom_path_for(id, custom_paths);
    let mut install_hint_override = None;

    let resolved: Option<PathBuf> = if let Some(custom_path) = custom.as_deref() {
        match resolve_custom_path(custom_path) {
            Some(path) => Some(path),
            None => {
                install_hint_override = Some(format!(
                    "Custom path `{}` for {} was not found or is not executable. {}",
                    custom_path,
                    display_name(id),
                    install_hint(id)
                ));
                None
            }
        }
    } else {
        which::which(binary_name(id)).ok()
    };

    let version = resolved.as_deref().and_then(probe_version);
    let available = resolved.is_some();
    let (authenticated, auth_hint) = match resolved.as_deref() {
        Some(path) => probe_authentication(id, path),
        None => (None, None),
    };

    AiProviderInfo {
        id,
        display_name: display_name(id).to_string(),
        binary_name: binary_name(id).to_string(),
        resolved_path: resolved.map(|path| path.to_string_lossy().into_owned()),
        available,
        version,
        install_hint: if available {
            None
        } else {
            Some(
                install_hint_override
                    .unwrap_or_else(|| install_hint(id).to_string()),
            )
        },
        authenticated,
        auth_hint,
    }
}

struct ProbeOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

fn run_probe(path: &Path, args: &[&str], timeout: Duration) -> Option<ProbeOutput> {
    let mut child = Command::new(path)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_thread = std::thread::spawn(move || read_pipe(stdout_pipe));
    let stderr_thread = std::thread::spawn(move || read_pipe(stderr_pipe));

    let deadline = Instant::now() + timeout;
    let mut status = None;
    loop {
        match child.try_wait() {
            Ok(Some(exit_status)) => {
                status = Some(exit_status);
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(_) => break,
        }
    }

    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();
    status.map(|exit_status| ProbeOutput {
        success: exit_status.success(),
        stdout,
        stderr,
    })
}

fn probe_version(path: &Path) -> Option<String> {
    let output = run_probe(path, &["--version"], VERSION_PROBE_TIMEOUT)?;
    let candidate = if output.stdout.trim().is_empty() {
        output.stderr
    } else {
        output.stdout
    };
    let line = candidate
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let mut version: String = line.chars().take(160).collect();
    if version.is_empty() {
        return None;
    }
    if version.ends_with('\r') {
        version.pop();
    }
    Some(version)
}

fn read_pipe(pipe: Option<impl Read>) -> String {
    let Some(mut pipe) = pipe else {
        return String::new();
    };
    let mut buf = Vec::new();
    let mut chunk = [0u8; 512];
    loop {
        match pipe.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if buf.len() < 4096 {
                    let remaining = 4096 - buf.len();
                    buf.extend_from_slice(&chunk[..n.min(remaining)]);
                }
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn probe_authentication(id: AiProviderId, path: &Path) -> (Option<bool>, Option<String>) {
    match id {
        AiProviderId::Claude => {
            let Some(output) = run_probe(path, &["auth", "status"], AUTH_PROBE_TIMEOUT) else {
                return (None, None);
            };
            let parsed = serde_json::from_str::<serde_json::Value>(output.stdout.trim()).ok();
            let logged_in = parsed
                .as_ref()
                .and_then(|value| value.get("loggedIn"))
                .and_then(serde_json::Value::as_bool);
            match logged_in {
                Some(true) => (Some(true), None),
                Some(false) => (
                    Some(false),
                    Some(
                        "Claude Code is installed but not logged in. Run `claude` and complete `/login`."
                            .to_string(),
                    ),
                ),
                None if output.stdout.contains("Not logged in")
                    || output.stderr.contains("Not logged in") =>
                {
                    (
                        Some(false),
                        Some(
                            "Claude Code is installed but not logged in. Run `claude` and complete `/login`."
                                .to_string(),
                        ),
                    )
                }
                None => (None, None),
            }
        }
        AiProviderId::Agy => {
            let Some(output) = run_probe(path, &["login", "--status"], AUTH_PROBE_TIMEOUT) else {
                return (None, None);
            };
            if output.success {
                (Some(true), None)
            } else {
                (
                    Some(false),
                    Some(
                        "Antigravity is installed but not signed in. Run `agy login`."
                            .to_string(),
                    ),
                )
            }
        }
        _ => (None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_prompt_args_match_verified_adapter() {
        assert_eq!(
            build_prompt_args(AiProviderId::Claude, "edit my timeline"),
            vec![
                "-p",
                "edit my timeline",
                "--output-format",
                "stream-json",
                "--verbose",
                "--permission-mode",
                "acceptEdits",
            ]
        );
    }

    #[test]
    fn agy_prompt_args_match_verified_adapter() {
        assert_eq!(
            build_prompt_args(AiProviderId::Agy, "add lower third"),
            vec![
                "--output-format",
                "stream-json",
                "--mode",
                "accept-edits",
                "--print=add lower third",
            ]
        );
    }

    #[test]
    fn opencode_prompt_args_match_verified_adapter() {
        assert_eq!(
            build_prompt_args(AiProviderId::OpenCode, "tighten cut"),
            vec!["run", "--format", "json", "--auto", "tighten cut"]
        );
    }

    #[test]
    fn codex_prompt_args_match_verified_adapter() {
        assert_eq!(
            build_prompt_args(AiProviderId::Codex, "fix timing"),
            vec!["exec", "--json", "fix timing"]
        );
    }

    #[test]
    fn interactive_adapters_use_bare_binary() {
        for id in PROVIDER_ORDER {
            assert!(build_interactive_args(id).is_empty());
            assert!(!binary_name(id).is_empty());
        }
        assert_eq!(binary_name(AiProviderId::Claude), "claude");
        assert_eq!(binary_name(AiProviderId::Codex), "codex");
        assert_eq!(binary_name(AiProviderId::Agy), "agy");
        assert_eq!(binary_name(AiProviderId::OpenCode), "opencode");
    }

    #[test]
    fn detect_providers_returns_all_four_in_stable_order() {
        let providers = detect_providers(None);
        let ids: Vec<AiProviderId> = providers.iter().map(|p| p.id).collect();
        assert_eq!(
            ids,
            vec![
                AiProviderId::Claude,
                AiProviderId::Codex,
                AiProviderId::Agy,
                AiProviderId::OpenCode,
            ]
        );
        for provider in &providers {
            assert!(!provider.display_name.is_empty());
            assert!(!provider.binary_name.is_empty());
            if !provider.available {
                assert!(provider.install_hint.is_some());
            }
        }
    }

    #[test]
    fn custom_binary_path_override_is_detected() {
        let temp = tempfile::tempdir().unwrap();
        let script = temp.path().join("fake-claude");
        std::fs::write(&script, "#!/bin/sh\necho 'claude 9.9.9-test'\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&script).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&script, perms).unwrap();
        }

        let mut custom = HashMap::new();
        custom.insert(
            "claude".to_string(),
            script.to_string_lossy().into_owned(),
        );
        let providers = detect_providers(Some(&custom));
        let claude = providers
            .iter()
            .find(|p| p.id == AiProviderId::Claude)
            .unwrap();
        assert!(claude.available);
        assert_eq!(
            claude.resolved_path.as_deref(),
            Some(script.to_string_lossy().as_ref())
        );
        assert_eq!(claude.version.as_deref(), Some("claude 9.9.9-test"));
        assert!(claude.install_hint.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn authentication_probes_report_login_state() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().unwrap();
        let claude_script = temp.path().join("fake-claude");
        std::fs::write(
            &claude_script,
            "#!/bin/sh\nif [ \"$1\" = \"auth\" ] && [ \"$2\" = \"status\" ]; then echo '{\"loggedIn\":false}'; exit 1; fi\necho 'claude 9.9.9-test'\n",
        )
        .unwrap();
        let agy_script = temp.path().join("fake-agy");
        std::fs::write(
            &agy_script,
            "#!/bin/sh\nif [ \"$1\" = \"login\" ] && [ \"$2\" = \"--status\" ]; then echo 'Signed in'; exit 0; fi\necho 'agy 1.5.30'\n",
        )
        .unwrap();
        for script in [&claude_script, &agy_script] {
            let mut perms = std::fs::metadata(script).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(script, perms).unwrap();
        }

        let mut custom = HashMap::new();
        custom.insert(
            "claude".to_string(),
            claude_script.to_string_lossy().into_owned(),
        );
        custom.insert(
            "agy".to_string(),
            agy_script.to_string_lossy().into_owned(),
        );
        let providers = detect_providers(Some(&custom));
        let claude = providers
            .iter()
            .find(|p| p.id == AiProviderId::Claude)
            .unwrap();
        assert!(claude.available);
        assert_eq!(claude.authenticated, Some(false));
        assert!(claude
            .auth_hint
            .as_deref()
            .unwrap_or_default()
            .contains("not logged in"));

        let agy = providers
            .iter()
            .find(|p| p.id == AiProviderId::Agy)
            .unwrap();
        assert!(agy.available);
        assert_eq!(agy.authenticated, Some(true));
        assert!(agy.auth_hint.is_none());
    }

    #[test]
    fn missing_custom_binary_reports_clean_unavailable_status() {
        let mut custom = HashMap::new();
        custom.insert(
            "codex".to_string(),
            "/definitely/not/a/real/codex-binary".to_string(),
        );
        let providers = detect_providers(Some(&custom));
        let codex = providers
            .iter()
            .find(|p| p.id == AiProviderId::Codex)
            .unwrap();
        assert!(!codex.available);
        assert!(codex.resolved_path.is_none());
        let hint = codex.install_hint.as_deref().unwrap_or_default();
        assert!(hint.contains("codex"));
    }

    #[test]
    fn resolve_binary_error_is_actionable_for_missing_override() {
        let err = resolve_binary(AiProviderId::Codex, Some("/no/such/codex")).unwrap_err();
        assert!(err.contains("Codex"));
        assert!(err.contains("/no/such/codex"));
        assert!(err.contains("not found"));
    }
}
