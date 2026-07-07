// SPDX-License-Identifier: MulanPSL-2.0

use scx_control_protocol::ErrorCode;

#[derive(Debug, thiserror::Error)]
pub enum SupervisorError {
    #[error("policy '{0}' is not registered")]
    PolicyNotFound(String),

    #[error("a policy is already running")]
    AlreadyRunning,

    #[error("no policy is running")]
    NotRunning,

    #[error("failed to spawn policy '{policy}': {message}")]
    SpawnFailed { policy: String, message: String },

    #[error("policy '{policy}' did not become ready within {timeout_ms} ms")]
    StartupTimeout { policy: String, timeout_ms: u64 },

    #[error("policy '{policy}' exited during startup: {status}")]
    StartupExit { policy: String, status: String },

    #[error("policy '{policy}' reported startup error: {message}")]
    StartupReportedError { policy: String, message: String },

    #[error("{0}")]
    Config(String),

    #[error("{0}")]
    Internal(String),
}

impl SupervisorError {
    pub fn error_code(&self) -> ErrorCode {
        match self {
            Self::PolicyNotFound(_) => ErrorCode::PolicyNotFound,
            Self::AlreadyRunning => ErrorCode::AlreadyRunning,
            Self::NotRunning => ErrorCode::NotRunning,
            Self::SpawnFailed { .. }
            | Self::StartupExit { .. }
            | Self::StartupReportedError { .. } => ErrorCode::SpawnFailed,
            Self::StartupTimeout { .. } => ErrorCode::StartupTimeout,
            Self::Config(_) => ErrorCode::ConfigError,
            Self::Internal(_) => ErrorCode::InternalError,
        }
    }
}

impl From<anyhow::Error> for SupervisorError {
    fn from(value: anyhow::Error) -> Self {
        Self::Internal(value.to_string())
    }
}
