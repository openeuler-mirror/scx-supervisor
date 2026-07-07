// SPDX-License-Identifier: MulanPSL-2.0

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Request {
    pub version: u32,
    pub id: String,
    #[serde(flatten)]
    pub command: Command,
}

impl Request {
    pub fn new(id: impl Into<String>, command: Command) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            id: id.into(),
            command,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub enum Command {
    Status,
    List,
    Stop,
    Start { policy: Option<String> },
    Restart,
    Switch { policy: String },
    Reload,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Response {
    pub version: u32,
    pub id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ProtocolError>,
}

impl Response {
    pub fn success(id: impl Into<String>, result: Value) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            id: id.into(),
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn failure(id: impl Into<String>, code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            id: id.into(),
            ok: false,
            result: None,
            error: Some(ProtocolError {
                code,
                message: message.into(),
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProtocolError {
    pub code: ErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidRequest,
    UnsupportedVersion,
    PolicyNotFound,
    AlreadyRunning,
    NotRunning,
    SpawnFailed,
    StartupTimeout,
    ConfigError,
    InternalError,
}

impl ErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::UnsupportedVersion => "unsupported_version",
            Self::PolicyNotFound => "policy_not_found",
            Self::AlreadyRunning => "already_running",
            Self::NotRunning => "not_running",
            Self::SpawnFailed => "spawn_failed",
            Self::StartupTimeout => "startup_timeout",
            Self::ConfigError => "config_error",
            Self::InternalError => "internal_error",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

pub fn encode_line<T: Serialize>(message: &T) -> Result<String, serde_json::Error> {
    let mut line = serde_json::to_string(message)?;
    line.push('\n');
    Ok(line)
}

pub fn decode_line<'a, T: Deserialize<'a>>(line: &'a str) -> Result<T, serde_json::Error> {
    serde_json::from_str(line.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_round_trip() {
        let request = Request::new(
            "42",
            Command::Switch {
                policy: "simple".to_string(),
            },
        );
        let line = encode_line(&request).unwrap();

        assert_eq!(
            line,
            "{\"version\":1,\"id\":\"42\",\"method\":\"switch\",\"params\":{\"policy\":\"simple\"}}\n"
        );
        assert_eq!(decode_line::<Request>(&line).unwrap(), request);
    }

    #[test]
    fn response_round_trip() {
        let response = Response::success("42", json!({"policy": "simple"}));
        let line = encode_line(&response).unwrap();
        assert_eq!(decode_line::<Response>(&line).unwrap(), response);
    }

    #[test]
    fn error_code_has_a_stable_text_form() {
        assert_eq!(ErrorCode::PolicyNotFound.to_string(), "policy_not_found");
    }
}
