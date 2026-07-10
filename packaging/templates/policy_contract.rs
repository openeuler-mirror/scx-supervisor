// SPDX-License-Identifier: MulanPSL-2.0
// Policy Contract v1 Rust reference snapshot; sync with tools/sync_policy_contract.sh.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use anyhow::Context;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const POLICY_PROTOCOL_VERSION: u32 = 1;
#[allow(dead_code)]
pub const POLICY_CONTRACT_TEMPLATE_REVISION: u32 = 1;
#[allow(dead_code)]
pub const ENV_POLICY_NAME: &str = "SCX_SUPERVISOR_POLICY_NAME";
#[allow(dead_code)]
pub const ENV_STATUS_PATH: &str = "SCX_SUPERVISOR_STATUS_PATH";
#[allow(dead_code)]
pub const ENV_PROTOCOL_VERSION: &str = "SCX_SUPERVISOR_PROTOCOL_VERSION";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatusState {
    Starting,
    Ready,
    Stopping,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StatusDocument {
    pub version: u32,
    pub state: StatusState,
    pub pid: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default)]
    pub details: Value,
}

impl StatusDocument {
    pub fn new(state: StatusState, details: Value) -> Self {
        Self {
            version: POLICY_PROTOCOL_VERSION,
            state,
            pid: std::process::id(),
            message: None,
            details,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            version: POLICY_PROTOCOL_VERSION,
            state: StatusState::Error,
            pid: std::process::id(),
            message: Some(message.into()),
            details: Value::Null,
        }
    }
}

pub fn setup_shutdown_signal() -> Result<Arc<AtomicBool>, std::io::Error> {
    let shutdown = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&shutdown))?;
    signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&shutdown))?;
    Ok(shutdown)
}

pub fn status_path_from_env() -> Option<PathBuf> {
    std::env::var_os(ENV_STATUS_PATH).map(PathBuf::from)
}

pub fn write_status(path: &Path, status: &StatusDocument) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed creating status directory '{}'", parent.display()))?;
    }

    let tmp_path = PathBuf::from(format!("{}.tmp.{}", path.display(), std::process::id()));
    let data = serde_json::to_vec_pretty(status)?;
    fs::write(&tmp_path, data)
        .with_context(|| format!("failed writing temporary status '{}'", tmp_path.display()))?;
    fs::rename(&tmp_path, path)
        .with_context(|| format!("failed publishing status '{}'", path.display()))?;
    Ok(())
}

#[allow(dead_code)]
pub fn read_status(path: &Path) -> anyhow::Result<StatusDocument> {
    let data = fs::read(path)
        .with_context(|| format!("failed reading policy status '{}'", path.display()))?;
    serde_json::from_slice(&data)
        .with_context(|| format!("failed parsing policy status '{}'", path.display()))
}

pub struct StatusReporter {
    path: Option<PathBuf>,
}

impl StatusReporter {
    pub fn from_env() -> Self {
        Self {
            path: status_path_from_env(),
        }
    }

    pub fn write(&self, status: &StatusDocument) -> anyhow::Result<()> {
        if let Some(path) = &self.path {
            write_status(path, status)?;
        }
        Ok(())
    }

    pub fn remove(&self) {
        if let Some(path) = &self.path {
            if let Err(err) = fs::remove_file(path) {
                if err.kind() != std::io::ErrorKind::NotFound {
                    log::warn!("failed removing status '{}': {}", path.display(), err);
                }
            }
        }
    }
}

impl Drop for StatusReporter {
    fn drop(&mut self) {
        self.remove();
    }
}
