//! EGMC — Elegant Geek MCP Client SDK (core).
//!
//! 纯 MCP 客户端组件：Streamable HTTP（主）/ stdio，initialize 协商与
//! `Mcp-Session-Id` 会话管理，tools / resources / prompts / completion / ping，
//! 保留原生 JSON 结果（含 `isError` / `structuredContent` / 扩展字段）。
//! 无 UI、无持久化配置、无隐式重试。

pub mod client;
pub mod config;
pub mod error;
pub mod types;

pub use client::{DEFAULT_PROTOCOL_VERSION, EgmcClient};
pub use config::{EgmcClientConfig, EgmcStdioConfig};
pub use error::EgmcError;
pub use types::{
    CallToolResult, CompleteResult, GetPromptResult, Prompt, ReadResourceResult, Resource,
    ResourceTemplate, ServerCapabilities, ServerInfo, Tool,
};
