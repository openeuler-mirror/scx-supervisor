// SPDX-License-Identifier: MulanPSL-2.0
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::error::SupervisorError;

pub const SCX_SUPERVISOR_VERSION: &str = "v0.2.0";

/// scx-supervisord default configuration file path
pub const DEFAULT_CONFIG_PATH: &str = "/etc/scx-supervisor/scx-supervisor.toml";

/// Unix socket path for IPC between scx-supervisord and scx-policyctl
pub const DEFAULT_SOCKET_PATH: &str = "/run/scx-supervisor/scx-supervisord.sock";

/// PID file path for scx-supervisord, used by systemd and external tools
pub const DEFAULT_PID_FILE: &str = "/run/scx-supervisor/scx-supervisord.pid";

/// Runtime state directory for policy readiness and status files.
pub const DEFAULT_RUNTIME_DIR: &str = "/run/scx-supervisor";

/// 默认日志级别
pub const DEFAULT_LOG_LEVEL: &str = "info";

/// 服务启动后默认加载的调度策略名称
pub const DEFAULT_POLICY_NAME: &str = "";

/// 重启失败次数耗尽后自动切换的回退策略名称
pub const DEFAULT_FALLBACK_POLICY: &str = "";

/// 策略进程崩溃后两次重启之间的等待时间（毫秒）
pub const DEFAULT_RESTART_DELAY_MS: u64 = 1_000;

/// 触发回退逻辑前允许的最大连续重启次数
pub const DEFAULT_MAX_RESTART_COUNT: u32 = 3;

pub const DEFAULT_STARTUP_TIMEOUT_MS: u64 = 5_000;
pub const DEFAULT_STOP_TIMEOUT_MS: u64 = 5_000;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ServiceConfig {
    pub socket_path: String,
    pub pid_file: String,
    pub runtime_dir: String,
    pub log_level: String,
    /// supervisor 自身的日志文件路径；未设置时输出到 stderr
    pub log_file: Option<String>,
    /// 若设置，控制 socket 的组所有权改为该组，权限设为 0o660，
    /// 使该组内用户无需 root 即可使用 scx-policyctl
    pub socket_group: Option<String>,
}

impl ServiceConfig {
    /// Check whether `self` can be reloaded from `other`. Fields that require
    /// a restart (socket_path, pid_file, log_level, log_file) must not change.
    pub fn reloadable_from(&self, other: &ServiceConfig) -> Result<(), String> {
        if self.socket_path != other.socket_path {
            return Err("socket_path requires a restart to change".to_string());
        }
        if self.pid_file != other.pid_file {
            return Err("pid_file requires a restart to change".to_string());
        }
        if self.log_level != other.log_level {
            return Err("log_level requires a restart to change".to_string());
        }
        if self.log_file != other.log_file {
            return Err("log_file requires a restart to change".to_string());
        }
        if self.socket_group != other.socket_group {
            return Err("socket_group requires a restart to change".to_string());
        }
        Ok(())
    }
}

impl Default for ServiceConfig {
    fn default() -> Self {
        Self {
            socket_path: DEFAULT_SOCKET_PATH.to_string(),
            pid_file: DEFAULT_PID_FILE.to_string(),
            runtime_dir: DEFAULT_RUNTIME_DIR.to_string(),
            log_level: DEFAULT_LOG_LEVEL.to_string(),
            log_file: None,
            socket_group: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct DefaultPolicyConfig {
    pub policy: String,
    pub auto_restart: bool,
    pub restart_delay_ms: u64,
    pub max_restart_count: u32,
    pub fallback_policy: String,
}

impl Default for DefaultPolicyConfig {
    fn default() -> Self {
        Self {
            policy: DEFAULT_POLICY_NAME.to_string(),
            auto_restart: true,
            restart_delay_ms: DEFAULT_RESTART_DELAY_MS,
            max_restart_count: DEFAULT_MAX_RESTART_COUNT,
            fallback_policy: DEFAULT_FALLBACK_POLICY.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ReadinessMode {
    #[default]
    Process,
    StatusFile,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct PolicyEntry {
    pub binary: String,
    pub args: Vec<String>,
    pub config: String,
    pub readiness: ReadinessMode,
    pub startup_timeout_ms: u64,
    pub stop_timeout_ms: u64,
}

impl Default for PolicyEntry {
    fn default() -> Self {
        Self {
            binary: String::new(),
            args: Vec::new(),
            config: String::new(),
            readiness: ReadinessMode::default(),
            startup_timeout_ms: DEFAULT_STARTUP_TIMEOUT_MS,
            stop_timeout_ms: DEFAULT_STOP_TIMEOUT_MS,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SupervisorConfig {
    pub service: ServiceConfig,
    #[serde(rename = "default")]
    pub default_policy: DefaultPolicyConfig,
    pub policies: HashMap<String, PolicyEntry>,
}

impl SupervisorConfig {
    pub fn load_from_file<P: AsRef<Path>>(path: P) -> anyhow::Result<Self> {
        let path = path.as_ref();
        let content = fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("failed to read config '{}': {}", path.display(), e))?;
        let config = toml::from_str::<SupervisorConfig>(&content)
            .map_err(|e| anyhow::anyhow!("failed to parse config '{}': {}", path.display(), e))?;

        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        if self.service.runtime_dir.is_empty() {
            anyhow::bail!("service.runtime_dir cannot be empty");
        }

        if !self.default_policy.policy.is_empty()
            && !self.policies.contains_key(&self.default_policy.policy)
        {
            anyhow::bail!(
                "default policy '{}' is not registered in [policies.*]",
                self.default_policy.policy
            );
        }

        if !self.default_policy.fallback_policy.is_empty()
            && !self
                .policies
                .contains_key(&self.default_policy.fallback_policy)
        {
            anyhow::bail!(
                "fallback policy '{}' is not registered in [policies.*]",
                self.default_policy.fallback_policy
            );
        }

        for (name, entry) in &self.policies {
            if entry.binary.is_empty() {
                anyhow::bail!("policies.{}.binary cannot be empty", name);
            }
            if entry.config.is_empty() {
                anyhow::bail!("policies.{}.config cannot be empty", name);
            }
            if entry.startup_timeout_ms == 0 {
                anyhow::bail!(
                    "policies.{}.startup_timeout_ms must be greater than 0",
                    name
                );
            }
            if entry.stop_timeout_ms == 0 {
                anyhow::bail!("policies.{}.stop_timeout_ms must be greater than 0", name);
            }
        }

        Ok(())
    }

    pub fn get_policy(&self, name: &str) -> Result<&PolicyEntry, SupervisorError> {
        self.policies
            .get(name)
            .ok_or_else(|| SupervisorError::PolicyNotFound(name.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_contract_fields_have_backward_compatible_defaults() {
        let config: SupervisorConfig = toml::from_str(
            r#"
            [default]
            policy = "simple"
            fallback_policy = "simple"

            [policies.simple]
            binary = "/bin/true"
            config = "/tmp/simple.toml"
            "#,
        )
        .unwrap();

        config.validate().unwrap();
        let entry = config.get_policy("simple").unwrap();
        assert_eq!(entry.readiness, ReadinessMode::Process);
        assert_eq!(entry.startup_timeout_ms, DEFAULT_STARTUP_TIMEOUT_MS);
        assert_eq!(entry.stop_timeout_ms, DEFAULT_STOP_TIMEOUT_MS);
    }

    #[test]
    fn validation_rejects_unknown_default_policy() {
        let mut config = SupervisorConfig::default();
        config.default_policy.policy = "missing".to_string();
        assert!(config.validate().is_err());
    }

    #[test]
    fn empty_default_policy_is_valid_for_a_server_only_installation() {
        SupervisorConfig::default().validate().unwrap();
    }
}
