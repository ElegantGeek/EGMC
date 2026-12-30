//! Error model shared by Rust API, JNI bridge and CLI probe.
//!
//! `code` 是稳定的机器可读错误类别；`message` 不包含 bearer token 或自定义请求头值。
//! `http_status` 携带 HTTP 响应码，`rpc_code` 携带 JSON-RPC error.code，`phase` 标识失败阶段。

use std::fmt;

use egmc_host::HostError;
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct EgmcError {
    code: &'static str,
    message: String,
    http_status: Option<u16>,
    rpc_code: Option<i64>,
    data: Option<Value>,
    phase: Option<&'static str>,
}

impl EgmcError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            http_status: None,
            rpc_code: None,
            data: None,
            phase: None,
        }
    }

    pub fn config(message: impl Into<String>) -> Self {
        Self::new("config", message).with_phase("config")
    }

    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new("invalid_argument", message)
    }

    pub fn not_connected(message: impl Into<String>) -> Self {
        Self::new("not_connected", message)
    }

    pub fn closed() -> Self {
        Self::new("closed", "客户端已关闭，不能再调用")
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new("internal", message)
    }

    pub fn parse(message: impl Into<String>, phase: &'static str) -> Self {
        Self::new("parse", message).with_phase(phase)
    }

    pub fn protocol(
        code: i64,
        message: impl Into<String>,
        data: Option<Value>,
        phase: &'static str,
    ) -> Self {
        Self {
            code: "protocol",
            message: message.into(),
            http_status: None,
            rpc_code: Some(code),
            data,
            phase: Some(phase),
        }
    }

    pub fn from_host(err: HostError, phase: &'static str) -> Self {
        Self {
            code: err.code,
            message: err.message,
            http_status: err.http_status,
            rpc_code: err.rpc_code,
            data: None,
            phase: Some(phase),
        }
    }

    pub fn timeout(phase: &'static str, timeout_ms: u64) -> Self {
        Self {
            code: "timeout",
            message: format!("请求超时（phase={phase}, timeoutMs={timeout_ms}）"),
            http_status: None,
            rpc_code: None,
            data: None,
            phase: Some(phase),
        }
    }

    pub fn with_phase(mut self, phase: &'static str) -> Self {
        if self.phase.is_none() {
            self.phase = Some(phase);
        }
        self
    }

    pub fn with_http_status(mut self, status: u16) -> Self {
        self.http_status = Some(status);
        self
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn http_status(&self) -> Option<u16> {
        self.http_status
    }

    pub fn rpc_code(&self) -> Option<i64> {
        self.rpc_code
    }

    pub fn data(&self) -> Option<&Value> {
        self.data.as_ref()
    }

    pub fn phase(&self) -> Option<&'static str> {
        self.phase
    }

    /// JSON form used by JNI envelopes and the CLI probe. Never includes secrets.
    pub fn to_json(&self) -> Value {
        json!({
            "code": self.code,
            "message": self.message,
            "httpStatus": self.http_status,
            "rpcCode": self.rpc_code,
            "phase": self.phase,
            "data": self.data,
        })
    }
}

impl fmt::Display for EgmcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.phase {
            Some(phase) => write!(f, "{}@{phase}: {}", self.code, self.message),
            None => write!(f, "{}: {}", self.code, self.message),
        }
    }
}

impl std::error::Error for EgmcError {}
