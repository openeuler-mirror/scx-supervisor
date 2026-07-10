// SPDX-License-Identifier: MulanPSL-2.0
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use scx_policy_sdk::{
    read_status, StatusDocument, StatusState, ENV_POLICY_NAME, ENV_PROTOCOL_VERSION,
    ENV_STATUS_PATH, POLICY_PROTOCOL_VERSION,
};

use crate::config::{PolicyEntry, ReadinessMode};
use crate::error::SupervisorError;

const WAIT_INTERVAL: Duration = Duration::from_millis(100);
static STATUS_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub struct PolicyProcess {
    policy_name: String,
    child: Child,
    started_at: Instant,
    status_path: PathBuf,
    stop_timeout: Duration,
}

impl PolicyProcess {
    pub fn spawn(
        policy_name: &str,
        entry: &PolicyEntry,
        runtime_dir: &Path,
    ) -> Result<Self, SupervisorError> {
        let binary = Path::new(&entry.binary);
        if !binary.exists() {
            return Err(SupervisorError::SpawnFailed {
                policy: policy_name.to_string(),
                message: format!("binary not found: {}", entry.binary),
            });
        }

        let status_path = make_status_path(runtime_dir, policy_name);
        if let Some(parent) = status_path.parent() {
            fs::create_dir_all(parent).map_err(|err| SupervisorError::SpawnFailed {
                policy: policy_name.to_string(),
                message: format!(
                    "failed creating runtime directory '{}': {}",
                    parent.display(),
                    err
                ),
            })?;
        }
        let _ = fs::remove_file(&status_path);

        log::info!(
            "Spawning policy '{}' => {} --config {}",
            policy_name,
            entry.binary,
            entry.config
        );

        let child = Command::new(&entry.binary)
            .args(&entry.args)
            .arg("--config")
            .arg(&entry.config)
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .env(ENV_POLICY_NAME, policy_name)
            .env(ENV_STATUS_PATH, &status_path)
            .env(ENV_PROTOCOL_VERSION, POLICY_PROTOCOL_VERSION.to_string())
            .spawn()
            .map_err(|err| SupervisorError::SpawnFailed {
                policy: policy_name.to_string(),
                message: format!("binary '{}': {}", entry.binary, err),
            })?;

        let mut process = Self {
            policy_name: policy_name.to_string(),
            child,
            started_at: Instant::now(),
            status_path,
            stop_timeout: Duration::from_millis(entry.stop_timeout_ms),
        };
        process.wait_until_ready(entry.readiness, entry.startup_timeout_ms)?;
        Ok(process)
    }

    pub fn policy_name(&self) -> &str {
        &self.policy_name
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn uptime(&self) -> Duration {
        self.started_at.elapsed()
    }

    pub fn status_path(&self) -> &Path {
        &self.status_path
    }

    pub fn status_document(&self) -> Option<StatusDocument> {
        read_status(&self.status_path).ok()
    }

    pub fn try_wait(&mut self) -> anyhow::Result<Option<ExitStatus>> {
        self.child
            .try_wait()
            .map_err(|e| anyhow::anyhow!("waitpid failed for '{}': {}", self.policy_name, e))
    }

    pub fn is_alive(&mut self) -> anyhow::Result<bool> {
        Ok(self.try_wait()?.is_none())
    }

    pub fn stop(&mut self) -> anyhow::Result<ExitStatus> {
        if let Some(status) = self.try_wait()? {
            self.remove_status_file();
            return Ok(status);
        }

        self.send_signal(libc::SIGTERM)?;

        let deadline = Instant::now() + self.stop_timeout;
        while Instant::now() < deadline {
            if let Some(status) = self.try_wait()? {
                self.remove_status_file();
                return Ok(status);
            }
            thread::sleep(WAIT_INTERVAL);
        }

        log::warn!(
            "Policy '{}' did not exit within {:?}, sending SIGKILL",
            self.policy_name,
            self.stop_timeout
        );
        self.force_kill()
    }

    pub fn force_kill(&mut self) -> anyhow::Result<ExitStatus> {
        if let Some(status) = self.try_wait()? {
            self.remove_status_file();
            return Ok(status);
        }

        self.send_signal(libc::SIGKILL)?;
        let status = self.child.wait().map_err(|e| {
            anyhow::anyhow!("failed waiting killed policy '{}': {}", self.policy_name, e)
        })?;
        self.remove_status_file();
        Ok(status)
    }

    fn send_signal(&self, signal: i32) -> anyhow::Result<()> {
        let rc = unsafe { libc::kill(self.pid() as i32, signal) };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            anyhow::bail!(
                "failed sending signal {} to policy '{}' pid {}: {}",
                signal,
                self.policy_name,
                self.pid(),
                err
            );
        }

        Ok(())
    }

    fn wait_until_ready(
        &mut self,
        readiness: ReadinessMode,
        startup_timeout_ms: u64,
    ) -> Result<(), SupervisorError> {
        if readiness == ReadinessMode::Process {
            if let Some(status) = self
                .try_wait()
                .map_err(|err| SupervisorError::Internal(err.to_string()))?
            {
                return Err(SupervisorError::StartupExit {
                    policy: self.policy_name.clone(),
                    status: status.to_string(),
                });
            }
            return Ok(());
        }

        let timeout = Duration::from_millis(startup_timeout_ms);
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            // Check the status file first: if the policy wrote an error and
            // then exited, we want to capture the detailed error rather than
            // a generic exit-status message.
            if self.status_path.exists() {
                match read_status(&self.status_path) {
                    Ok(status) if status.version != POLICY_PROTOCOL_VERSION => {
                        let message =
                            format!("unsupported policy protocol version {}", status.version);
                        let _ = self.force_kill();
                        return Err(SupervisorError::StartupReportedError {
                            policy: self.policy_name.clone(),
                            message,
                        });
                    }
                    Ok(status) if status.pid != self.pid() => {
                        let message = format!(
                            "status pid {} does not match policy pid {}",
                            status.pid,
                            self.pid()
                        );
                        let _ = self.force_kill();
                        return Err(SupervisorError::StartupReportedError {
                            policy: self.policy_name.clone(),
                            message,
                        });
                    }
                    Ok(status) if status.state == StatusState::Ready => return Ok(()),
                    Ok(status) if status.state == StatusState::Error => {
                        let message = status
                            .message
                            .unwrap_or_else(|| "policy reported an unspecified error".to_string());
                        let _ = self.force_kill();
                        return Err(SupervisorError::StartupReportedError {
                            policy: self.policy_name.clone(),
                            message,
                        });
                    }
                    Ok(_) => {}
                    Err(err) => {
                        let _ = self.force_kill();
                        return Err(SupervisorError::StartupReportedError {
                            policy: self.policy_name.clone(),
                            message: err.to_string(),
                        });
                    }
                }
            }

            if let Some(status) = self
                .try_wait()
                .map_err(|err| SupervisorError::Internal(err.to_string()))?
            {
                self.remove_status_file();
                return Err(SupervisorError::StartupExit {
                    policy: self.policy_name.clone(),
                    status: status.to_string(),
                });
            }

            thread::sleep(WAIT_INTERVAL);
        }

        let _ = self.force_kill();
        Err(SupervisorError::StartupTimeout {
            policy: self.policy_name.clone(),
            timeout_ms: startup_timeout_ms,
        })
    }

    fn remove_status_file(&self) {
        if let Err(err) = fs::remove_file(&self.status_path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                log::warn!(
                    "failed removing policy status '{}': {}",
                    self.status_path.display(),
                    err
                );
            }
        }
    }
}

impl Drop for PolicyProcess {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        self.remove_status_file();
    }
}

fn make_status_path(runtime_dir: &Path, policy_name: &str) -> PathBuf {
    let safe_name: String = policy_name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let sequence = STATUS_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    runtime_dir.join("policies").join(format!(
        "{}-{}-{}.json",
        safe_name,
        std::process::id(),
        sequence
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    fn write_policy_script(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("mock-policy.sh");
        let mut file = fs::File::create(&path).unwrap();
        file.write_all(format!("#!/bin/sh\n{}\n", body).as_bytes())
            .unwrap();
        file.sync_all().unwrap();
        drop(file);
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).unwrap();
        path
    }

    fn entry(binary: &Path, readiness: ReadinessMode) -> PolicyEntry {
        PolicyEntry {
            binary: "/bin/sh".to_string(),
            args: vec![binary.display().to_string()],
            config: "/tmp/mock-policy.toml".to_string(),
            readiness,
            startup_timeout_ms: 1_000,
            stop_timeout_ms: 1_000,
        }
    }

    #[test]
    fn status_file_readiness_and_graceful_stop() {
        let temp = tempfile::tempdir().unwrap();
        let script = write_policy_script(
            temp.path(),
            r#"printf '{"version":1,"state":"ready","pid":%s,"details":{}}\n' "$$" > "$SCX_SUPERVISOR_STATUS_PATH"
trap 'exit 0' TERM INT
while :; do sleep 1; done"#,
        );

        let mut process = PolicyProcess::spawn(
            "mock",
            &entry(&script, ReadinessMode::StatusFile),
            temp.path(),
        )
        .unwrap();
        assert_eq!(process.status_document().unwrap().state, StatusState::Ready);
        assert!(process.stop().unwrap().success());
        assert!(!process.status_path().exists());
    }

    #[test]
    fn status_file_readiness_times_out() {
        let temp = tempfile::tempdir().unwrap();
        let script = write_policy_script(
            temp.path(),
            "trap 'exit 0' TERM INT\nwhile :; do sleep 1; done",
        );
        let mut config = entry(&script, ReadinessMode::StatusFile);
        config.startup_timeout_ms = 100;

        let error = PolicyProcess::spawn("mock", &config, temp.path()).unwrap_err();
        assert!(matches!(error, SupervisorError::StartupTimeout { .. }));
    }

    #[test]
    fn stop_escalates_to_sigkill_after_timeout() {
        let temp = tempfile::tempdir().unwrap();
        let script = write_policy_script(temp.path(), "trap '' TERM\nwhile :; do sleep 1; done");
        let mut config = entry(&script, ReadinessMode::Process);
        config.stop_timeout_ms = 100;

        let mut process = PolicyProcess::spawn("mock", &config, temp.path()).unwrap();
        assert!(!process.stop().unwrap().success());
    }
}
