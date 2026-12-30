//! stdio transport: newline-delimited JSON-RPC over a child process.
//!
//! Desktop / Rust only (Android AAR 仅提供 Streamable HTTP)。不内置重试与重连；
//! 进程退出、超长行、超限响应都返回明确错误。

use std::fmt;
use std::process::Stdio;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::HostError;

/// Configuration for spawning the MCP server process.
#[derive(Clone)]
pub struct HostStdioConfig {
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub max_response_bytes: usize,
}

impl fmt::Debug for HostStdioConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostStdioConfig")
            .field("command", &self.command)
            .field("args_count", &self.args.len())
            .field(
                "env_keys",
                &self.env.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            )
            .field("max_response_bytes", &self.max_response_bytes)
            .finish()
    }
}

struct Inner {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    /// Bytes already read from stdout but not yet consumed as a complete line.
    /// Kept across calls so a timed-out read never loses partial output.
    pending: Vec<u8>,
}

pub struct StdioTransport {
    inner: tokio::sync::Mutex<Inner>,
    max_response_bytes: usize,
}

impl StdioTransport {
    pub fn spawn(config: &HostStdioConfig) -> Result<Self, HostError> {
        let mut command = Command::new(&config.command);
        command
            .args(&config.args)
            .envs(config.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().map_err(|e| {
            HostError::transport(format!(
                "启动 stdio 服务进程失败（command={}）: {e}",
                config.command
            ))
        })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| HostError::transport("无法获取子进程 stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| HostError::transport("无法获取子进程 stdout"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| HostError::transport("无法获取子进程 stderr"))?;

        // Drain stderr with a fixed buffer so the child never blocks writing logs and a
        // single huge stderr line cannot cause unbounded allocation; discard content to
        // avoid leaking credentials the server might echo.
        tokio::spawn(async move {
            let mut stderr = stderr;
            let mut buf = [0u8; 4096];
            loop {
                match stderr.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });

        Ok(Self {
            inner: tokio::sync::Mutex::new(Inner {
                child,
                stdin: Some(stdin),
                stdout: BufReader::new(stdout),
                pending: Vec::new(),
            }),
            max_response_bytes: config.max_response_bytes,
        })
    }

    /// Write one JSON-RPC envelope. For notifications (`expected_id = None`) this
    /// only flushes the line; for requests it waits for the matching response id.
    pub async fn post(
        &self,
        body: &Value,
        expected_id: Option<i64>,
    ) -> Result<Vec<Value>, HostError> {
        let line = serde_json::to_string(body)
            .map_err(|e| HostError::new("internal", format!("序列化请求失败: {e}")))?;
        let mut guard = self.inner.lock().await;
        let Inner {
            child,
            stdin,
            stdout,
            pending,
        } = &mut *guard;

        let stdin = stdin
            .as_mut()
            .ok_or_else(|| HostError::new("closed", "stdio 进程 stdin 已关闭"))?;
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| HostError::transport(format!("写入 stdio 进程失败: {e}")))?;
        stdin
            .write_all(b"\n")
            .await
            .map_err(|e| HostError::transport(format!("写入 stdio 进程失败: {e}")))?;
        stdin
            .flush()
            .await
            .map_err(|e| HostError::transport(format!("刷新 stdio 进程失败: {e}")))?;

        let Some(expected_id) = expected_id else {
            return Ok(Vec::new());
        };

        let mut messages = Vec::new();
        let mut total = 0usize;
        loop {
            let remaining = self.max_response_bytes.saturating_sub(total);
            let Some(buf) = read_line_limited(stdout, pending, remaining).await? else {
                let status = child.try_wait().ok().flatten();
                let detail = match status {
                    Some(s) => format!("退出状态 {s}"),
                    None => "stdout 已到 EOF".to_string(),
                };
                return Err(HostError::transport(format!(
                    "stdio 服务进程已关闭，未收到请求 id={expected_id} 的响应（{detail}）"
                )));
            };
            total += buf.len();
            if total > self.max_response_bytes {
                return Err(HostError::response_too_large(self.max_response_bytes));
            }
            let text = String::from_utf8_lossy(&buf);
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let value: Value = serde_json::from_str(trimmed)
                .map_err(|e| HostError::parse(format!("stdio 输出不是合法 JSON-RPC 行: {e}")))?;
            let matched = value.get("id").and_then(Value::as_i64) == Some(expected_id)
                && (value.get("result").is_some() || value.get("error").is_some());
            messages.push(value);
            if matched {
                return Ok(messages);
            }
        }
    }

    pub async fn close(&self) -> Result<(), HostError> {
        let mut guard = self.inner.lock().await;
        guard.stdin.take(); // closes stdin -> peer sees EOF
        let _ = guard.child.start_kill();
        let _ = guard.child.wait().await;
        Ok(())
    }
}

/// Read one `\n`-terminated line without ever buffering more than `limit + chunk` bytes.
///
/// Complete lines left in `pending` are returned before touching the reader; partial bytes
/// stay in `pending` across future cancellations (e.g. request timeout), so bytes are never
/// lost from the stream.
async fn read_line_limited(
    reader: &mut BufReader<ChildStdout>,
    pending: &mut Vec<u8>,
    limit: usize,
) -> Result<Option<Vec<u8>>, HostError> {
    loop {
        if let Some(pos) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=pos).collect();
            if line.len() > limit {
                return Err(HostError::response_too_large(limit));
            }
            return Ok(Some(line));
        }
        if pending.len() > limit {
            return Err(HostError::response_too_large(limit));
        }
        let (chunk_len, eof) = {
            let available = reader
                .fill_buf()
                .await
                .map_err(|e| HostError::transport(format!("读取 stdio 进程输出失败: {e}")))?;
            if available.is_empty() {
                (0usize, true)
            } else {
                pending.extend_from_slice(available);
                (available.len(), false)
            }
        };
        if eof {
            return if pending.is_empty() {
                Ok(None)
            } else {
                Ok(Some(std::mem::take(pending)))
            };
        }
        reader.consume(chunk_len);
    }
}
