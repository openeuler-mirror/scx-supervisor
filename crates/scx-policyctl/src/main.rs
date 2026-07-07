// SPDX-License-Identifier: MulanPSL-2.0

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

use clap::{Parser, Subcommand};
use scx_control_protocol::{
    decode_line, encode_line, Command as ProtocolCommand, Request, Response,
};
use serde_json::Value;

const DEFAULT_SOCKET_PATH: &str = "/run/scx-supervisor/scx-supervisord.sock";
const VERSION: &str = "v0.2.0";

/// scx-supervisord control utility
#[derive(Parser, Debug)]
#[command(name = "scx-policyctl", version = VERSION, about = "CLI tool for controlling scx-supervisord")]
struct Cli {
    /// Unix socket path
    #[arg(short = 's', long = "socket", value_name = "PATH", default_value = DEFAULT_SOCKET_PATH)]
    socket: String,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Show scheduler status
    Status,
    /// List available policies
    List,
    /// Stop the current policy
    Stop,
    /// Start a policy
    Start {
        /// Policy name (optional)
        policy: Option<String>,
    },
    /// Restart the current policy
    Restart,
    /// Switch to a different policy
    Switch {
        /// Policy name
        policy: String,
    },
    /// Reload configuration
    Reload,
}

impl From<Command> for ProtocolCommand {
    fn from(command: Command) -> Self {
        match command {
            Command::Status => Self::Status,
            Command::List => Self::List,
            Command::Stop => Self::Stop,
            Command::Start { policy } => Self::Start { policy },
            Command::Restart => Self::Restart,
            Command::Switch { policy } => Self::Switch { policy },
            Command::Reload => Self::Reload,
        }
    }
}

fn send_request(socket_path: &str, request: &Request) -> anyhow::Result<Response> {
    let mut stream = UnixStream::connect(socket_path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            anyhow::anyhow!(
                "permission denied connecting to '{}': check that you are root or in the configured socket group",
                socket_path
            )
        } else {
            anyhow::anyhow!("failed to connect to '{}': {}", socket_path, e)
        }
    })?;
    stream.write_all(encode_line(request)?.as_bytes())?;
    stream.flush()?;

    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    if line.is_empty() {
        anyhow::bail!("server closed the connection without a response");
    }
    decode_line(&line).map_err(Into::into)
}

fn print_result(command: &ProtocolCommand, result: Value) {
    match command {
        ProtocolCommand::List => {
            if let Some(policies) = result.get("policies").and_then(Value::as_array) {
                for policy in policies {
                    if let Some(policy) = policy.as_str() {
                        println!("{}", policy);
                    }
                }
            }
        }
        ProtocolCommand::Status => {
            for key in [
                "state",
                "supervisor_version",
                "policy",
                "policy_binary",
                "pid",
                "uptime_secs",
                "restart_count",
                "fallback_locked",
                "last_failure",
            ] {
                let value = result.get(key).cloned().unwrap_or(Value::Null);
                println!("{}={}", key, display_value(&value));
            }
            if let Some(status) = result.get("policy_status") {
                if !status.is_null() {
                    println!(
                        "policy_status={}",
                        serde_json::to_string_pretty(status).unwrap_or_else(|_| status.to_string())
                    );
                }
            }
        }
        _ => println!(
            "{}",
            serde_json::to_string_pretty(&result).unwrap_or_else(|_| result.to_string())
        ),
    }
}

fn display_value(value: &Value) -> String {
    match value {
        Value::Null => "-".to_string(),
        Value::String(value) => value.clone(),
        _ => value.to_string(),
    }
}

fn main() {
    env_logger::Builder::from_default_env()
        .format_timestamp(None)
        .init();

    let cli = Cli::parse();
    let command = ProtocolCommand::from(cli.command);
    let request = Request::new(std::process::id().to_string(), command.clone());

    let response = match send_request(&cli.socket, &request) {
        Ok(response) => response,
        Err(e) => {
            eprintln!("ERROR: {}", e);
            std::process::exit(1);
        }
    };

    if response.ok {
        if let Some(result) = response.result {
            print_result(&command, result);
        }
        return;
    }

    if let Some(error) = response.error {
        eprintln!("ERROR [{}]: {}", error.code, error.message);
    } else {
        eprintln!("ERROR: server returned an unsuccessful response without details");
    }
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use scx_control_protocol::PROTOCOL_VERSION;

    #[test]
    fn cli_command_maps_to_protocol_command() {
        assert_eq!(
            ProtocolCommand::from(Command::Switch {
                policy: "simple".to_string()
            }),
            ProtocolCommand::Switch {
                policy: "simple".to_string()
            }
        );
    }

    #[test]
    fn request_uses_current_protocol_version() {
        let request = Request::new("1", ProtocolCommand::Status);
        assert_eq!(request.version, PROTOCOL_VERSION);
    }
}
