//! EGMC transport layer.
//!
//! - [`http`]: Streamable HTTP (JSON + SSE responses, session id, bearer/custom headers, size limits)
//! - [`stdio`]: newline-delimited JSON-RPC over a child process (desktop / Rust; Android AAR 仅 HTTP)
//! - [`sse`]: incremental `text/event-stream` parser used by the HTTP transport
//!
//! This crate does not know MCP method semantics; it only moves JSON-RPC envelopes
//! and maps transport-level failures into [`HostError`].

pub mod http;
pub mod sse;
pub mod stdio;

use std::fmt;

/// Transport-level error. `code` is a stable machine-readable identifier;
/// `message` must never contain bearer tokens or custom header values.
#[derive(Debug, Clone)]
pub struct HostError {
    pub code: &'static str,
    pub message: String,
    pub http_status: Option<u16>,
    pub rpc_code: Option<i64>,
}

impl HostError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            http_status: None,
            rpc_code: None,
        }
    }

    pub fn config(message: impl Into<String>) -> Self {
        Self::new("config", message)
    }

    pub fn transport(message: impl Into<String>) -> Self {
        Self::new("transport", message)
    }

    pub fn parse(message: impl Into<String>) -> Self {
        Self::new("parse", message)
    }

    pub fn http(status: u16, message: impl Into<String>) -> Self {
        Self {
            code: "http",
            message: message.into(),
            http_status: Some(status),
            rpc_code: None,
        }
    }

    pub fn response_too_large(limit: usize) -> Self {
        Self::new(
            "response_too_large",
            format!("响应体超过上限 maxResponseBytes={limit} B"),
        )
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for HostError {}
