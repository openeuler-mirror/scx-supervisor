// SPDX-License-Identifier: MulanPSL-2.0

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use scx_control_protocol::{
    decode_line, encode_line, Command, ErrorCode, Request, Response, PROTOCOL_VERSION,
};
use serde_json::{json, Value};

use crate::config::{SupervisorConfig, SCX_SUPERVISOR_VERSION};
use crate::error::SupervisorError;
use crate::monitor::PolicyMonitor;

const ACCEPT_POLL_INTERVAL: Duration = Duration::from_millis(200);
const MAX_REQUEST_LINE: usize = 65536;

pub type SharedMonitor = Arc<Mutex<PolicyMonitor>>;

pub fn spawn_control_server(
    socket_path: String,
    config_path: String,
    monitor: SharedMonitor,
    shutdown: Arc<AtomicBool>,
    socket_group: Option<String>,
) -> anyhow::Result<thread::JoinHandle<()>> {
    if let Some(parent) = Path::new(&socket_path).parent() {
        fs::create_dir_all(parent)?;
    }

    if Path::new(&socket_path).exists() {
        match UnixStream::connect(&socket_path) {
            Ok(_) => {
                return Err(anyhow::anyhow!(
                    "another scx-supervisord instance is already running (socket '{}' is active)",
                    socket_path
                ));
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::ConnectionRefused
                    || e.kind() == std::io::ErrorKind::NotFound =>
            {
                fs::remove_file(&socket_path)?;
            }
            Err(e) => {
                return Err(anyhow::anyhow!(
                    "failed to check control socket '{}': {}",
                    socket_path,
                    e
                ));
            }
        }
    }

    let listener = UnixListener::bind(&socket_path)
        .map_err(|e| anyhow::anyhow!("failed to bind unix socket '{}': {}", socket_path, e))?;

    if let Some(ref group_name) = socket_group {
        let group_name_c = std::ffi::CString::new(group_name.as_str())
            .map_err(|_| anyhow::anyhow!("socket_group contains null byte"))?;
        let grp = unsafe { libc::getgrnam(group_name_c.as_ptr()) };
        if grp.is_null() {
            return Err(anyhow::anyhow!(
                "socket_group '{}' does not exist",
                group_name
            ));
        }
        let gid = unsafe { (*grp).gr_gid };
        let socket_c = std::ffi::CString::new(socket_path.as_str())
            .map_err(|_| anyhow::anyhow!("socket_path contains null byte"))?;
        let ret = unsafe { libc::chown(socket_c.as_ptr(), u32::MAX, gid) };
        if ret != 0 {
            return Err(anyhow::anyhow!(
                "failed to chown socket '{}' to group '{}': {}",
                socket_path,
                group_name,
                std::io::Error::last_os_error()
            ));
        }
        fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o660)).map_err(|e| {
            anyhow::anyhow!(
                "failed to set socket permissions on '{}': {}",
                socket_path,
                e
            )
        })?;
    } else {
        fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600)).map_err(|e| {
            anyhow::anyhow!(
                "failed to set socket permissions on '{}': {}",
                socket_path,
                e
            )
        })?;
    }
    listener.set_nonblocking(true)?;

    let handle = thread::spawn(move || {
        log::info!(
            "Control socket listening on {} (protocol v{})",
            socket_path,
            PROTOCOL_VERSION
        );

        while !shutdown.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _addr)) => {
                    if let Err(e) = handle_client(stream, &monitor, &config_path, &shutdown) {
                        log::warn!("control request failed: {}", e);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(ACCEPT_POLL_INTERVAL);
                }
                Err(e) => {
                    log::error!("control socket accept failed: {}", e);
                    thread::sleep(ACCEPT_POLL_INTERVAL);
                }
            }
        }

        if let Err(e) = fs::remove_file(&socket_path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                log::warn!("failed removing control socket '{}': {}", socket_path, e);
            }
        }
    });

    Ok(handle)
}

fn handle_client(
    mut stream: UnixStream,
    monitor: &SharedMonitor,
    config_path: &str,
    shutdown: &Arc<AtomicBool>,
) -> anyhow::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;

    let mut bytes: Vec<u8> = Vec::new();
    let mut buf = [0u8; 1];
    loop {
        if shutdown.load(Ordering::Relaxed) {
            return Err(anyhow::anyhow!("shutting down"));
        }

        match stream.read(&mut buf) {
            Ok(0) => break, // EOF
            Ok(_) => {
                bytes.push(buf[0]);
                if bytes.len() > MAX_REQUEST_LINE {
                    return Err(anyhow::anyhow!("request line exceeds maximum length"));
                }
                if buf[0] == b'\n' {
                    break;
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Err(anyhow::anyhow!("read timeout on control socket"));
            }
            Err(e) => return Err(anyhow::anyhow!("read error: {}", e)),
        }
    }

    let line =
        String::from_utf8(bytes).map_err(|e| anyhow::anyhow!("invalid UTF-8 in request: {}", e))?;

    let response = match decode_line::<Request>(&line) {
        Ok(request) => handle_request(request, monitor, config_path),
        Err(err) => Response::failure(
            "unknown",
            ErrorCode::InvalidRequest,
            format!("invalid JSON request: {}", err),
        ),
    };

    stream.write_all(encode_line(&response)?.as_bytes())?;
    stream.flush()?;
    Ok(())
}

fn handle_request(request: Request, monitor: &SharedMonitor, config_path: &str) -> Response {
    if request.version != PROTOCOL_VERSION {
        return Response::failure(
            request.id,
            ErrorCode::UnsupportedVersion,
            format!(
                "unsupported protocol version {}; expected {}",
                request.version, PROTOCOL_VERSION
            ),
        );
    }

    match execute_command(request.command, monitor, config_path) {
        Ok(result) => Response::success(request.id, result),
        Err(err) => Response::failure(request.id, err.error_code(), err.to_string()),
    }
}

fn execute_command(
    command: Command,
    monitor: &SharedMonitor,
    config_path: &str,
) -> Result<Value, SupervisorError> {
    match command {
        Command::Switch { policy } => {
            lock_monitor(monitor)?.switch_policy(&policy)?;
            Ok(json!({"policy": policy}))
        }
        Command::Stop => {
            lock_monitor(monitor)?.stop_current()?;
            Ok(json!({"state": "idle"}))
        }
        Command::Start { policy } => {
            let mut monitor = lock_monitor(monitor)?;
            match policy {
                Some(policy) => {
                    monitor.start_policy(&policy, false)?;
                    Ok(json!({"policy": policy}))
                }
                None => {
                    monitor.start_default_policy_if_idle()?;
                    Ok(json!({
                        "policy": monitor.current_policy_name().unwrap_or("unknown")
                    }))
                }
            }
        }
        Command::Restart => {
            let mut monitor = lock_monitor(monitor)?;
            monitor.restart_current()?;
            Ok(json!({
                "policy": monitor.current_policy_name().unwrap_or("unknown")
            }))
        }
        Command::Status => {
            let monitor = lock_monitor(monitor)?;
            let snapshot = monitor.snapshot();
            Ok(json!({
                "state": format!("{:?}", snapshot.state).to_lowercase(),
                "policy": snapshot.policy_name,
                "pid": snapshot.pid,
                "uptime_secs": snapshot.uptime_secs,
                "restart_count": snapshot.restart_count,
                "fallback_locked": snapshot.fallback_locked,
                "last_failure": snapshot.last_failure,
                "policy_status": snapshot.policy_status,
                "supervisor_version": SCX_SUPERVISOR_VERSION.trim_start_matches('v'),
                "policy_binary": snapshot.policy_binary,
            }))
        }
        Command::List => {
            let policies = lock_monitor(monitor)?.list_policies();
            Ok(json!({"policies": policies}))
        }
        Command::Reload => {
            let new_config = SupervisorConfig::load_from_file(config_path)
                .map_err(|err| SupervisorError::Config(err.to_string()))?;
            lock_monitor(monitor)?.reload_config(new_config)?;
            Ok(json!({"reloaded": true}))
        }
    }
}

fn lock_monitor(
    monitor: &SharedMonitor,
) -> Result<std::sync::MutexGuard<'_, PolicyMonitor>, SupervisorError> {
    monitor
        .lock()
        .map_err(|_| SupervisorError::Internal("monitor lock poisoned".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SupervisorConfig;
    use std::io::{BufRead, BufReader};

    #[test]
    fn rejects_unsupported_protocol_version() {
        let monitor = Arc::new(Mutex::new(PolicyMonitor::new(SupervisorConfig::default())));
        let response = handle_request(
            Request {
                version: PROTOCOL_VERSION + 1,
                id: "7".to_string(),
                command: Command::Status,
            },
            &monitor,
            "/does/not/matter",
        );

        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, ErrorCode::UnsupportedVersion);
    }

    #[test]
    fn list_returns_sorted_policy_names() {
        let mut config = SupervisorConfig::default();
        config
            .policies
            .insert("zeta".to_string(), crate::config::PolicyEntry::default());
        config
            .policies
            .insert("alpha".to_string(), crate::config::PolicyEntry::default());
        let monitor = Arc::new(Mutex::new(PolicyMonitor::new(config)));

        let response = handle_request(
            Request::new("1", Command::List),
            &monitor,
            "/does/not/matter",
        );

        assert_eq!(
            response.result.unwrap(),
            json!({"policies": ["alpha", "zeta"]})
        );
    }

    #[test]
    fn status_exposes_optional_package_manager_fields() {
        let monitor = Arc::new(Mutex::new(PolicyMonitor::new(SupervisorConfig::default())));
        let response = handle_request(
            Request::new("status-fields", Command::Status),
            &monitor,
            "/does/not/matter",
        );
        let result = response.result.unwrap();
        assert_eq!(result["supervisor_version"], "0.2.0");
        assert!(result["policy_binary"].is_null());
    }

    #[test]
    fn serves_a_json_request_over_the_unix_socket() {
        let temp = tempfile::tempdir().unwrap();
        let monitor = Arc::new(Mutex::new(PolicyMonitor::new(SupervisorConfig::default())));
        let config_path = temp.path().join("config.toml").display().to_string();
        let (mut stream, server_stream) = match UnixStream::pair() {
            Ok(pair) => pair,
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                // Some restricted build sandboxes disable AF_UNIX entirely.
                return;
            }
            Err(err) => panic!("failed creating Unix socket pair: {}", err),
        };
        let server_monitor = Arc::clone(&monitor);
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn(move || {
            handle_client(server_stream, &server_monitor, &config_path, &shutdown)
        });

        if let Err(err) = stream.write_all(
            encode_line(&Request::new("socket-test", Command::Status))
                .unwrap()
                .as_bytes(),
        ) {
            drop(stream);
            let _ = thread.join();
            if err.kind() == std::io::ErrorKind::PermissionDenied {
                return;
            }
            panic!("failed writing Unix socket request: {}", err);
        }
        stream.flush().unwrap();

        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        let response: Response = decode_line(&line).unwrap();
        assert!(response.ok);
        assert_eq!(response.id, "socket-test");

        thread.join().unwrap().unwrap();
    }
}
