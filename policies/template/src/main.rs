// SPDX-License-Identifier: MulanPSL-2.0

use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use anyhow::{bail, Context};
use clap::Parser;
mod policy_contract;
use policy_contract::{setup_shutdown_signal, StatusDocument, StatusReporter, StatusState};
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
#[serde(default)]
struct PolicyConfig {
    log_level: String,
    heartbeat_secs: u64,
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            log_level: "info".to_string(),
            heartbeat_secs: 5,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "scx_policy_template",
    version,
    about = "Minimal scx-supervisor policy template"
)]
struct Cli {
    #[arg(short = 'c', long = "config", value_name = "FILE")]
    config: String,
}

fn load_and_attach_scheduler() -> anyhow::Result<()> {
    bail!("policy template has no scheduler implementation; replace load_and_attach_scheduler()")
}

fn main() {
    let exit_code = match run() {
        Ok(()) => 0,
        Err((code, err)) => {
            eprintln!("FATAL: {err:#}");
            code
        }
    };
    std::process::exit(exit_code);
}

fn run() -> Result<(), (i32, anyhow::Error)> {
    let cli = Cli::parse();
    let config_text = std::fs::read_to_string(&cli.config)
        .with_context(|| format!("failed to read config '{}'", cli.config))
        .map_err(|err| (1, err))?;
    let config: PolicyConfig = toml::from_str(&config_text)
        .with_context(|| format!("failed to parse config '{}'", cli.config))
        .map_err(|err| (1, err))?;

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(&config.log_level))
        .init();

    let reporter = StatusReporter::from_env();
    reporter
        .write(&StatusDocument::new(
            StatusState::Starting,
            json!({"config": cli.config}),
        ))
        .map_err(|err| (3, err))?;

    let shutdown = setup_shutdown_signal().map_err(|err| (3, err.into()))?;
    if let Err(err) = load_and_attach_scheduler() {
        let message = format!("scheduler attach failed: {err:#}");
        let _ = reporter.write(&StatusDocument::error(&message));
        return Err((2, anyhow::anyhow!(message)));
    }

    // Ready is unreachable in the unmodified template. Keep it after the
    // scheduler attach call when implementing a real policy.
    reporter
        .write(&StatusDocument::new(
            StatusState::Ready,
            json!({"scheduler": "replace-with-policy-name"}),
        ))
        .map_err(|err| (3, err))?;

    while !shutdown.load(Ordering::Relaxed) {
        log::debug!("policy template heartbeat");
        thread::sleep(Duration::from_secs(config.heartbeat_secs.max(1)));
    }

    // Detach BPF and restore policy-owned system state before reporting
    // Stopping or returning from the real implementation.
    reporter
        .write(&StatusDocument::new(StatusState::Stopping, json!({})))
        .map_err(|err| (3, err))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmodified_template_cannot_report_a_scheduler_as_ready() {
        assert!(load_and_attach_scheduler().is_err());
    }
}
