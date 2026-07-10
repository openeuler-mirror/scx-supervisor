// SPDX-License-Identifier: MulanPSL-2.0
use std::thread;
use std::time::{Duration, Instant};

use scx_policy_sdk::StatusDocument;

use crate::config::SupervisorConfig;
use crate::error::SupervisorError;
use crate::process::PolicyProcess;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisorState {
    Idle,
    Loading,
    Running,
    Stopping,
    Failed,
    Recovering,
    Fallback,
}

#[derive(Debug, Clone)]
pub struct StatusSnapshot {
    pub state: SupervisorState,
    pub policy_name: Option<String>,
    pub pid: Option<u32>,
    pub uptime_secs: Option<u64>,
    pub restart_count: u32,
    pub last_failure: Option<String>,
    /// 进入 Fallback 状态后被锁定，需要手动执行 switch/restart 才能解锁
    pub fallback_locked: bool,
    pub policy_status: Option<StatusDocument>,
    /// Configured binary path for the active policy. This lets package
    /// managers map a running policy back to an installed version.
    pub policy_binary: Option<String>,
}

pub struct PolicyMonitor {
    config: SupervisorConfig,
    state: SupervisorState,
    current: Option<PolicyProcess>,
    restart_count: u32,
    last_failure: Option<String>,
    last_transition: Instant,
    /// Fallback 锁定标志：进入 Fallback 后设为 true，防止无限崩溃循环
    fallback_locked: bool,
}

impl PolicyMonitor {
    pub fn new(config: SupervisorConfig) -> Self {
        Self {
            config,
            state: SupervisorState::Idle,
            current: None,
            restart_count: 0,
            last_failure: None,
            last_transition: Instant::now(),
            fallback_locked: false,
        }
    }

    pub fn start_default_policy(&mut self) -> Result<(), SupervisorError> {
        let name = self.config.default_policy.policy.clone();
        if name.is_empty() {
            self.set_state(SupervisorState::Idle);
            return Ok(());
        }
        self.start_policy(&name, false)
    }

    pub fn start_initial_policy(&mut self) -> Result<(), SupervisorError> {
        match self.start_default_policy() {
            Ok(()) => Ok(()),
            Err(default_error) => {
                let fallback = self.config.default_policy.fallback_policy.clone();
                if fallback.is_empty() || fallback == self.config.default_policy.policy {
                    return Err(default_error);
                }

                log::warn!(
                    "Default policy failed during startup, attempting fallback '{}': {}",
                    fallback,
                    default_error
                );
                self.start_policy(&fallback, false)
            }
        }
    }

    pub fn start_default_policy_if_idle(&mut self) -> Result<(), SupervisorError> {
        if self.current.is_some() {
            return Err(SupervisorError::AlreadyRunning);
        }
        if self.config.default_policy.policy.is_empty() {
            return Err(SupervisorError::Config(
                "no default policy is configured; use start <policy>".to_string(),
            ));
        }
        self.start_default_policy()
    }

    pub fn start_policy(
        &mut self,
        policy_name: &str,
        is_recovery: bool,
    ) -> Result<(), SupervisorError> {
        if self.current.is_some() {
            return Err(SupervisorError::AlreadyRunning);
        }

        self.set_state(SupervisorState::Loading);
        let entry = self.config.get_policy(policy_name)?.clone();
        let process = match PolicyProcess::spawn(
            policy_name,
            &entry,
            std::path::Path::new(&self.config.service.runtime_dir),
        ) {
            Ok(process) => process,
            Err(err) => {
                self.last_failure = Some(err.to_string());
                self.set_state(SupervisorState::Failed);
                return Err(err);
            }
        };
        let pid = process.pid();

        self.current = Some(process);
        if !is_recovery {
            self.restart_count = 0;
        }
        self.last_failure = None;
        self.set_state(SupervisorState::Running);

        log::info!("Policy '{}' is now running with pid {}", policy_name, pid);
        Ok(())
    }

    pub fn stop_current(&mut self) -> Result<(), SupervisorError> {
        let Some(mut process) = self.current.take() else {
            self.set_state(SupervisorState::Idle);
            return Ok(());
        };

        self.set_state(SupervisorState::Stopping);
        let policy_name = process.policy_name().to_string();
        let status = process
            .stop()
            .map_err(|err| SupervisorError::Internal(err.to_string()))?;
        log::info!("Policy '{}' stopped with status {:?}", policy_name, status);
        self.set_state(SupervisorState::Idle);
        Ok(())
    }

    pub fn switch_policy(&mut self, policy_name: &str) -> Result<(), SupervisorError> {
        // Validate before stopping the current policy.
        self.config.get_policy(policy_name)?;

        if let Some(current) = self.current.as_ref() {
            if current.policy_name() == policy_name {
                return Ok(());
            }
        }

        // 手动 switch 解除 Fallback 锁定，清零错误计数器
        if self.fallback_locked {
            log::info!(
                "Clearing Fallback lock via manual switch to '{}'",
                policy_name
            );
            self.fallback_locked = false;
            self.restart_count = 0;
        }

        let previous_policy = self.current.as_ref().map(|p| p.policy_name().to_string());
        self.stop_current()?;

        if let Err(e) = self.start_policy(policy_name, false) {
            self.last_failure = Some(format!("failed switching to '{}': {}", policy_name, e));
            self.set_state(SupervisorState::Failed);

            let fallback = self.config.default_policy.fallback_policy.clone();
            if !fallback.is_empty() && fallback != policy_name {
                log::warn!(
                    "Switch to '{}' failed, attempting fallback '{}'",
                    policy_name,
                    fallback
                );
                if let Err(fallback_err) = self.start_policy(&fallback, false) {
                    self.last_failure = Some(format!(
                        "failed switching to '{}' and fallback '{}': {}",
                        policy_name, fallback, fallback_err
                    ));
                    return Err(e);
                }
            } else if let Some(previous_policy) = previous_policy {
                log::warn!(
                    "Switch to '{}' failed, attempting previous policy '{}'",
                    policy_name,
                    previous_policy
                );
                if self.start_policy(&previous_policy, false).is_err() {
                    return Err(e);
                }
            } else {
                return Err(e);
            }
            return Err(e);
        }

        Ok(())
    }

    pub fn restart_current(&mut self) -> Result<(), SupervisorError> {
        // 手动 restart 解除 Fallback 锁定，清零错误计数器
        if self.fallback_locked {
            log::info!("Clearing Fallback lock via manual restart");
            self.fallback_locked = false;
            self.restart_count = 0;
        }
        let policy_name = match self.current.as_ref() {
            Some(process) => process.policy_name().to_string(),
            None if !self.config.default_policy.policy.is_empty() => {
                self.config.default_policy.policy.clone()
            }
            None => return Err(SupervisorError::NotRunning),
        };
        self.stop_current()?;
        self.start_policy(&policy_name, false)
    }

    pub fn tick(&mut self) -> Result<(), SupervisorError> {
        let Some(process) = self.current.as_mut() else {
            return Ok(());
        };

        if let Some(status) = process
            .try_wait()
            .map_err(|err| SupervisorError::Internal(err.to_string()))?
        {
            let policy_name = process.policy_name().to_string();
            let failure = format!("policy '{}' exited unexpectedly: {:?}", policy_name, status);
            log::warn!("{}", failure);
            self.current = None;
            self.last_failure = Some(failure);
            self.set_state(SupervisorState::Failed);
            self.handle_failure(&policy_name)?;
        }

        Ok(())
    }

    pub fn shutdown(&mut self) -> Result<(), SupervisorError> {
        self.stop_current()
    }

    pub fn list_policies(&self) -> Vec<String> {
        let mut names: Vec<String> = self.config.policies.keys().cloned().collect();
        names.sort();
        names
    }

    pub fn reload_config(&mut self, new_config: SupervisorConfig) -> Result<(), SupervisorError> {
        new_config
            .validate()
            .map_err(|err| SupervisorError::Config(err.to_string()))?;

        self.config
            .service
            .reloadable_from(&new_config.service)
            .map_err(|err| {
                SupervisorError::Config(format!("changes to {} require a restart", err))
            })?;

        self.config = new_config;
        log::info!("scx-supervisord configuration reloaded successfully");
        Ok(())
    }

    pub fn snapshot(&self) -> StatusSnapshot {
        let (policy_name, pid, uptime_secs, policy_status) = match self.current.as_ref() {
            Some(process) => (
                Some(process.policy_name().to_string()),
                Some(process.pid()),
                Some(process.uptime().as_secs()),
                process.status_document(),
            ),
            None => (None, None, None, None),
        };

        let policy_binary = policy_name.as_ref().and_then(|name| {
            self.config
                .policies
                .get(name)
                .map(|entry| entry.binary.clone())
        });

        StatusSnapshot {
            state: self.state,
            policy_name,
            pid,
            uptime_secs,
            restart_count: self.restart_count,
            last_failure: self.last_failure.clone(),
            fallback_locked: self.fallback_locked,
            policy_status,
            policy_binary,
        }
    }

    pub fn current_policy_name(&self) -> Option<&str> {
        self.current.as_ref().map(|p| p.policy_name())
    }

    fn handle_failure(&mut self, failed_policy: &str) -> Result<(), SupervisorError> {
        // Fallback 锁定状态下拒绝自动恢复，防止无限崩溃循环
        if self.fallback_locked {
            log::error!(
                "Policy '{}' crashed while Fallback is locked. \
                 Manual intervention required: 'scx-policyctl switch <policy>' or 'scx-policyctl restart'",
                failed_policy
            );
            self.set_state(SupervisorState::Idle);
            return Ok(());
        }

        if self.config.default_policy.auto_restart {
            let max_restart = self.config.default_policy.max_restart_count;
            let delay = Duration::from_millis(self.config.default_policy.restart_delay_ms);

            while self.restart_count < max_restart {
                self.restart_count += 1;
                self.set_state(SupervisorState::Recovering);
                log::warn!(
                    "Recovering policy '{}' ({}/{}) after {:?}",
                    failed_policy,
                    self.restart_count,
                    max_restart,
                    delay
                );
                thread::sleep(delay);

                match self.start_policy(failed_policy, true) {
                    Ok(()) => return Ok(()),
                    Err(e) => {
                        let message =
                            format!("failed restarting policy '{}': {}", failed_policy, e);
                        log::error!("{}", message);
                        self.last_failure = Some(message);
                        self.set_state(SupervisorState::Failed);
                    }
                }
            }
        }

        let fallback = self.config.default_policy.fallback_policy.clone();
        if fallback.is_empty() {
            self.set_state(SupervisorState::Idle);
            return Ok(());
        }

        self.set_state(SupervisorState::Fallback);
        self.fallback_locked = true;
        self.restart_count = 0;
        log::warn!(
            "Falling back from policy '{}' to '{}'",
            failed_policy,
            fallback
        );
        self.start_policy(&fallback, false)
    }

    fn set_state(&mut self, state: SupervisorState) {
        if self.state != state {
            log::info!(
                "Supervisor state transition: {:?} -> {:?}",
                self.state,
                state
            );
            self.state = state;
            self.last_transition = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        DefaultPolicyConfig, PolicyEntry, ReadinessMode, ServiceConfig, SupervisorConfig,
    };
    use std::collections::HashMap;
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    fn write_policy_script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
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

    fn policy_entry(binary: &Path) -> PolicyEntry {
        PolicyEntry {
            binary: "/bin/sh".to_string(),
            args: vec![binary.display().to_string()],
            config: "/tmp/mock.toml".to_string(),
            readiness: ReadinessMode::StatusFile,
            startup_timeout_ms: 1_000,
            stop_timeout_ms: 1_500,
        }
    }

    fn config(
        runtime_dir: &Path,
        policies: HashMap<String, PolicyEntry>,
        auto_restart: bool,
        max_restart_count: u32,
        fallback_policy: &str,
    ) -> SupervisorConfig {
        SupervisorConfig {
            service: ServiceConfig {
                runtime_dir: runtime_dir.display().to_string(),
                ..ServiceConfig::default()
            },
            default_policy: DefaultPolicyConfig {
                policy: "crash".to_string(),
                auto_restart,
                restart_delay_ms: 0,
                max_restart_count,
                fallback_policy: fallback_policy.to_string(),
            },
            policies,
        }
    }

    #[test]
    fn restarts_a_policy_after_an_unexpected_exit() {
        let temp = tempfile::tempdir().unwrap();
        let crash = write_policy_script(
            temp.path(),
            "crash.sh",
            r#"printf '{"version":1,"state":"ready","pid":%s,"details":{}}\n' "$$" > "$SCX_SUPERVISOR_STATUS_PATH"
sleep 0.1
exit 3"#,
        );
        let policies = HashMap::from([("crash".to_string(), policy_entry(&crash))]);
        let mut monitor = PolicyMonitor::new(config(temp.path(), policies, true, 2, ""));

        monitor.start_default_policy().unwrap();
        thread::sleep(Duration::from_millis(250));
        monitor.tick().unwrap();

        let snapshot = monitor.snapshot();
        assert_eq!(snapshot.state, SupervisorState::Running);
        assert_eq!(snapshot.restart_count, 1);
        assert_eq!(snapshot.policy_name.as_deref(), Some("crash"));
        let _ = monitor.shutdown();
    }

    #[test]
    fn switches_to_fallback_after_a_crash() {
        let temp = tempfile::tempdir().unwrap();
        let crash = write_policy_script(
            temp.path(),
            "crash.sh",
            r#"printf '{"version":1,"state":"ready","pid":%s,"details":{}}\n' "$$" > "$SCX_SUPERVISOR_STATUS_PATH"
sleep 0.1
exit 3"#,
        );
        let stable = write_policy_script(
            temp.path(),
            "stable.sh",
            r#"printf '{"version":1,"state":"ready","pid":%s,"details":{}}\n' "$$" > "$SCX_SUPERVISOR_STATUS_PATH"
trap 'exit 0' TERM INT
while :; do sleep 1; done"#,
        );
        let policies = HashMap::from([
            ("crash".to_string(), policy_entry(&crash)),
            ("stable".to_string(), policy_entry(&stable)),
        ]);
        let mut monitor = PolicyMonitor::new(config(temp.path(), policies, false, 0, "stable"));

        monitor.start_default_policy().unwrap();
        thread::sleep(Duration::from_millis(250));
        monitor.tick().unwrap();

        let snapshot = monitor.snapshot();
        assert_eq!(snapshot.state, SupervisorState::Running);
        assert_eq!(snapshot.policy_name.as_deref(), Some("stable"));
        assert!(snapshot.fallback_locked);
        monitor.shutdown().unwrap();
    }

    #[test]
    fn unknown_switch_target_does_not_stop_current_policy() {
        let temp = tempfile::tempdir().unwrap();
        let stable = write_policy_script(
            temp.path(),
            "stable.sh",
            r#"printf '{"version":1,"state":"ready","pid":%s,"details":{}}\n' "$$" > "$SCX_SUPERVISOR_STATUS_PATH"
trap 'exit 0' TERM INT
while :; do sleep 1; done"#,
        );
        let policies = HashMap::from([("stable".to_string(), policy_entry(&stable))]);
        let mut monitor = PolicyMonitor::new(config(temp.path(), policies, false, 0, ""));
        monitor.start_policy("stable", false).unwrap();
        let pid = monitor.snapshot().pid;

        let error = monitor.switch_policy("missing").unwrap_err();
        assert!(matches!(error, SupervisorError::PolicyNotFound(_)));
        assert_eq!(monitor.snapshot().pid, pid);
        assert_eq!(monitor.current_policy_name(), Some("stable"));

        monitor.shutdown().unwrap();
    }

    #[test]
    fn startup_uses_fallback_when_default_fails() {
        let temp = tempfile::tempdir().unwrap();
        let failing = write_policy_script(temp.path(), "failing.sh", "exit 1");
        let stable = write_policy_script(
            temp.path(),
            "stable.sh",
            r#"printf '{"version":1,"state":"ready","pid":%s,"details":{}}\n' "$$" > "$SCX_SUPERVISOR_STATUS_PATH"
trap 'exit 0' TERM INT
while :; do sleep 1; done"#,
        );
        let policies = HashMap::from([
            ("crash".to_string(), policy_entry(&failing)),
            ("stable".to_string(), policy_entry(&stable)),
        ]);
        let mut monitor = PolicyMonitor::new(config(temp.path(), policies, false, 0, "stable"));

        monitor.start_initial_policy().unwrap();
        assert_eq!(monitor.current_policy_name(), Some("stable"));
        monitor.shutdown().unwrap();
    }
}
