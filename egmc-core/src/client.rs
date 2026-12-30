//! MCP client session state machine and high-level API.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

use egmc_host::HostError;
use egmc_host::http::HttpTransport;
use egmc_host::stdio::StdioTransport;
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

use crate::config::{EgmcClientConfig, EgmcStdioConfig};
use crate::error::EgmcError;
use crate::types::{
    CallToolResult, CompleteResult, GetPromptResult, Prompt, ReadResourceResult, Resource,
    ResourceTemplate, ServerCapabilities, ServerInfo, Tool,
};

/// Protocol version requested in `initialize`. Servers may negotiate a different one.
pub const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";
const CLIENT_NAME: &str = "egmc";
const MAX_PAGES: usize = 1000;

enum Transport {
    Http(HttpTransport),
    Stdio(StdioTransport),
}

struct SessionState {
    connected: bool,
    session_id: Option<String>,
    protocol_version: Option<String>,
    server_info: Option<ServerInfo>,
    capabilities: Option<ServerCapabilities>,
}

/// EGMC client. All network calls are async and serialized per client instance.
pub struct EgmcClient {
    transport: Transport,
    state: Mutex<SessionState>,
    io_lock: AsyncMutex<()>,
    next_id: AtomicI64,
    closed: AtomicBool,
    timeout_ms: u64,
}

impl EgmcClient {
    /// Connect over Streamable HTTP and complete `initialize` + `notifications/initialized`.
    pub async fn connect(config: EgmcClientConfig) -> Result<Self, EgmcError> {
        config.validate()?;
        let http = HttpTransport::new(&config.to_host_config())
            .map_err(|e| EgmcError::from_host(e, "config"))?;
        let client = Self {
            transport: Transport::Http(http),
            state: Mutex::new(SessionState {
                connected: false,
                session_id: None,
                protocol_version: None,
                server_info: None,
                capabilities: None,
            }),
            io_lock: AsyncMutex::new(()),
            next_id: AtomicI64::new(1),
            closed: AtomicBool::new(false),
            timeout_ms: config.timeout_ms,
        };
        if let Err(err) = client.initialize().await {
            let _ = client.close().await;
            return Err(err);
        }
        Ok(client)
    }

    /// Connect to a local MCP server over stdio (Rust / desktop only).
    pub async fn connect_stdio(config: EgmcStdioConfig) -> Result<Self, EgmcError> {
        config.validate()?;
        let stdio = StdioTransport::spawn(&config.to_host_config())
            .map_err(|e| EgmcError::from_host(e, "config"))?;
        let client = Self {
            transport: Transport::Stdio(stdio),
            state: Mutex::new(SessionState {
                connected: false,
                session_id: None,
                protocol_version: None,
                server_info: None,
                capabilities: None,
            }),
            io_lock: AsyncMutex::new(()),
            next_id: AtomicI64::new(1),
            closed: AtomicBool::new(false),
            timeout_ms: config.timeout_ms,
        };
        if let Err(err) = client.initialize().await {
            let _ = client.close().await;
            return Err(err);
        }
        Ok(client)
    }

    async fn initialize(&self) -> Result<(), EgmcError> {
        let params = json!({
            "protocolVersion": DEFAULT_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {
                "name": CLIENT_NAME,
                "version": env!("CARGO_PKG_VERSION")
            }
        });
        let (result, _raw) = self
            .exchange_request("initialize", params, None, "initialize", false)
            .await?
            .ok_or_else(|| EgmcError::internal("initialize 未返回结果").with_phase("initialize"))?;
        let obj = result
            .as_object()
            .ok_or_else(|| EgmcError::parse("initialize 结果不是 JSON 对象", "initialize"))?;
        let protocol_version = obj
            .get("protocolVersion")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| EgmcError::parse("initialize 结果缺少 protocolVersion", "initialize"))?
            .to_string();
        let capabilities = obj
            .get("capabilities")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if !capabilities.is_object() {
            return Err(EgmcError::parse(
                "initialize 结果的 capabilities 不是对象",
                "initialize",
            ));
        }
        let server_info_raw = obj
            .get("serverInfo")
            .cloned()
            .ok_or_else(|| EgmcError::parse("initialize 结果缺少 serverInfo", "initialize"))?;
        let instructions = obj
            .get("instructions")
            .and_then(Value::as_str)
            .map(str::to_string);
        let server_info = ServerInfo::from_initialize(
            &server_info_raw,
            &protocol_version,
            instructions.as_deref(),
        )
        .map_err(|e| e.with_phase("initialize"))?;

        {
            let mut st = self
                .state
                .lock()
                .map_err(|_| EgmcError::internal("session state lock poisoned"))?;
            st.protocol_version = Some(protocol_version);
            st.server_info = Some(server_info);
            st.capabilities = Some(ServerCapabilities::from_value(capabilities));
            st.connected = true;
        }

        self.exchange_notification("notifications/initialized", Value::Null, "initialized")
            .await?;
        Ok(())
    }

    /// Close the session: for HTTP sends best-effort `DELETE` with `Mcp-Session-Id`
    /// (2xx / 404 / 405 are treated as closed); for stdio terminates the child process.
    pub async fn close(&self) -> Result<(), EgmcError> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let (session_id, protocol_version) = {
            let st = self
                .state
                .lock()
                .map_err(|_| EgmcError::internal("session state lock poisoned"))?;
            (st.session_id.clone(), st.protocol_version.clone())
        };
        match &self.transport {
            Transport::Http(http) => {
                let Some(sid) = session_id.filter(|s| !s.is_empty()) else {
                    return Ok(());
                };
                let fut = http.delete(&sid, protocol_version.as_deref());
                let result =
                    tokio::time::timeout(Duration::from_millis(self.timeout_ms), fut).await;
                match result {
                    Err(_) => Err(EgmcError::timeout("close", self.timeout_ms)),
                    Ok(Err(e)) => Err(EgmcError::from_host(e, "close")),
                    Ok(Ok(status)) => {
                        if (200..300).contains(&status) || status == 404 || status == 405 {
                            Ok(())
                        } else {
                            Err(
                                EgmcError::new("http", format!("关闭会话失败: HTTP {status}"))
                                    .with_http_status(status)
                                    .with_phase("close"),
                            )
                        }
                    }
                }
            }
            Transport::Stdio(stdio) => stdio
                .close()
                .await
                .map_err(|e| EgmcError::from_host(e, "close")),
        }
    }

    /// Whether the client finished `initialize` and has not been closed.
    pub fn is_connected(&self) -> bool {
        if self.closed.load(Ordering::SeqCst) {
            return false;
        }
        self.state.lock().map(|st| st.connected).unwrap_or(false)
    }

    /// Server info returned by `initialize` (with negotiated protocol version).
    pub fn server_info(&self) -> Option<ServerInfo> {
        self.state.lock().ok().and_then(|st| st.server_info.clone())
    }

    /// Server capabilities returned by `initialize`.
    pub fn capabilities(&self) -> Option<ServerCapabilities> {
        self.state
            .lock()
            .ok()
            .and_then(|st| st.capabilities.clone())
    }

    /// Negotiated protocol version (from `initialize` response).
    pub fn protocol_version(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|st| st.protocol_version.clone())
    }

    /// Current `Mcp-Session-Id` (if the server issued one).
    pub fn session_id(&self) -> Option<String> {
        self.state.lock().ok().and_then(|st| st.session_id.clone())
    }

    // ---------------------------------------------------------------------
    // MCP operations
    // ---------------------------------------------------------------------

    /// `tools/list` (all pages, following `nextCursor`).
    pub async fn list_tools(&self) -> Result<Vec<Tool>, EgmcError> {
        let items = self
            .list_paginated("tools/list", "tools", "tools/list")
            .await?;
        items
            .into_iter()
            .map(|v| Tool::from_value(v).map_err(|e| e.with_phase("tools/list")))
            .collect()
    }

    /// `tools/call`. `isError=true` is returned as `Ok(CallToolResult { is_error: true, .. })`.
    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<CallToolResult, EgmcError> {
        if name.trim().is_empty() {
            return Err(
                EgmcError::invalid_argument("call_tool 的 name 不能为空").with_phase("tools/call")
            );
        }
        let arguments = normalize_arguments(arguments, "tools/call")?;
        let result = self
            .request_result(
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
                "tools/call",
            )
            .await?;
        CallToolResult::from_value(result).map_err(|e| e.with_phase("tools/call"))
    }

    /// `resources/list` (all pages).
    pub async fn list_resources(&self) -> Result<Vec<Resource>, EgmcError> {
        let items = self
            .list_paginated("resources/list", "resources", "resources/list")
            .await?;
        items
            .into_iter()
            .map(|v| Resource::from_value(v).map_err(|e| e.with_phase("resources/list")))
            .collect()
    }

    /// `resources/read`.
    pub async fn read_resource(&self, uri: &str) -> Result<ReadResourceResult, EgmcError> {
        if uri.trim().is_empty() {
            return Err(EgmcError::invalid_argument("read_resource 的 uri 不能为空")
                .with_phase("resources/read"));
        }
        let result = self
            .request_result("resources/read", json!({ "uri": uri }), "resources/read")
            .await?;
        ReadResourceResult::from_value(result).map_err(|e| e.with_phase("resources/read"))
    }

    /// `resources/templates/list` (all pages).
    pub async fn list_resource_templates(&self) -> Result<Vec<ResourceTemplate>, EgmcError> {
        let items = self
            .list_paginated(
                "resources/templates/list",
                "resourceTemplates",
                "resources/templates/list",
            )
            .await?;
        items
            .into_iter()
            .map(|v| {
                ResourceTemplate::from_value(v)
                    .map_err(|e| e.with_phase("resources/templates/list"))
            })
            .collect()
    }

    /// `prompts/list` (all pages).
    pub async fn list_prompts(&self) -> Result<Vec<Prompt>, EgmcError> {
        let items = self
            .list_paginated("prompts/list", "prompts", "prompts/list")
            .await?;
        items
            .into_iter()
            .map(|v| Prompt::from_value(v).map_err(|e| e.with_phase("prompts/list")))
            .collect()
    }

    /// `prompts/get`.
    pub async fn get_prompt(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<GetPromptResult, EgmcError> {
        if name.trim().is_empty() {
            return Err(EgmcError::invalid_argument("get_prompt 的 name 不能为空")
                .with_phase("prompts/get"));
        }
        let mut params = json!({ "name": name });
        if !arguments.is_null() {
            let obj = arguments.as_object().ok_or_else(|| {
                EgmcError::invalid_argument("get_prompt 的 arguments 必须是 JSON 对象或 null")
                    .with_phase("prompts/get")
            })?;
            params["arguments"] = Value::Object(obj.clone());
        }
        let result = self
            .request_result("prompts/get", params, "prompts/get")
            .await?;
        GetPromptResult::from_value(result).map_err(|e| e.with_phase("prompts/get"))
    }

    /// `completion/complete` (only when the server advertises the completions capability).
    pub async fn complete(
        &self,
        ref_value: Value,
        argument_name: &str,
        argument_value: &str,
    ) -> Result<CompleteResult, EgmcError> {
        if argument_name.trim().is_empty() {
            return Err(
                EgmcError::invalid_argument("complete 的 argument name 不能为空")
                    .with_phase("completion/complete"),
            );
        }
        if !ref_value.is_object() {
            return Err(EgmcError::invalid_argument(
                "complete 的 ref 必须是 JSON 对象（ref/prompt 或 ref/resource）",
            )
            .with_phase("completion/complete"));
        }
        let params = json!({
            "ref": ref_value,
            "argument": { "name": argument_name, "value": argument_value }
        });
        let result = self
            .request_result("completion/complete", params, "completion/complete")
            .await?;
        CompleteResult::from_value(result).map_err(|e| e.with_phase("completion/complete"))
    }

    /// `ping`.
    pub async fn ping(&self) -> Result<(), EgmcError> {
        let _ = self.request_result("ping", Value::Null, "ping").await?;
        Ok(())
    }

    /// Raw JSON-RPC call: returns the `result` JSON untouched.
    pub async fn call_raw(&self, method: &str, params: Value) -> Result<Value, EgmcError> {
        if method.trim().is_empty() || method.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(EgmcError::invalid_argument(
                "call_raw 的 method 不能为空或含空白/控制字符",
            )
            .with_phase("call_raw"));
        }
        self.request_result(method, params, "call_raw").await
    }

    // ---------------------------------------------------------------------
    // Internal request pipeline
    // ---------------------------------------------------------------------

    async fn list_paginated(
        &self,
        method: &str,
        items_key: &str,
        phase: &'static str,
    ) -> Result<Vec<Value>, EgmcError> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let result = self.request_result(method, params, phase).await?;
            let obj = result
                .as_object()
                .ok_or_else(|| EgmcError::parse(format!("{method} 结果不是 JSON 对象"), phase))?;
            match obj.get(items_key) {
                Some(Value::Array(items)) => out.extend(items.iter().cloned()),
                Some(Value::Null) | None => {}
                Some(_) => {
                    return Err(EgmcError::parse(
                        format!("{method} 结果的 {items_key} 必须是数组"),
                        phase,
                    ));
                }
            }
            cursor = obj
                .get("nextCursor")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            if cursor.is_none() {
                return Ok(out);
            }
        }
        Err(EgmcError::new(
            "protocol",
            format!("{method} 分页超过 {MAX_PAGES} 页上限（nextCursor 未终止）"),
        )
        .with_phase(phase))
    }

    async fn request_result(
        &self,
        method: &str,
        params: Value,
        phase: &'static str,
    ) -> Result<Value, EgmcError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (result, _raw) = self
            .exchange_request(method, params, Some(id), phase, true)
            .await?
            .ok_or_else(|| EgmcError::internal("request 未返回结果").with_phase(phase))?;
        Ok(result)
    }

    async fn exchange_request(
        &self,
        method: &str,
        params: Value,
        explicit_id: Option<i64>,
        phase: &'static str,
        require_connected: bool,
    ) -> Result<Option<(Value, Value)>, EgmcError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(EgmcError::closed().with_phase(phase));
        }
        let _guard = self.io_lock.lock().await;
        if self.closed.load(Ordering::SeqCst) {
            return Err(EgmcError::closed().with_phase(phase));
        }
        let (session_id, protocol_version) = {
            let st = self
                .state
                .lock()
                .map_err(|_| EgmcError::internal("session state lock poisoned"))?;
            if require_connected && !st.connected {
                return Err(
                    EgmcError::not_connected("客户端尚未完成 connect/initialize").with_phase(phase),
                );
            }
            (st.session_id.clone(), st.protocol_version.clone())
        };
        let id = explicit_id.unwrap_or_else(|| self.next_id.fetch_add(1, Ordering::SeqCst));
        let mut envelope = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        if !params.is_null() {
            envelope["params"] = params;
        }

        let messages = self
            .transport_post(
                &envelope,
                session_id.as_deref(),
                protocol_version.as_deref(),
                Some(id),
                phase,
            )
            .await?;

        for message in messages {
            let msg_obj = match message.as_object() {
                Some(o) => o,
                None => continue,
            };
            if msg_obj.get("id").and_then(Value::as_i64) != Some(id) {
                continue; // notifications or unrelated messages
            }
            if let Some(err) = msg_obj.get("error").filter(|e| !e.is_null()) {
                let code = err.get("code").and_then(Value::as_i64).unwrap_or(-32603);
                let message_text = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("未知 JSON-RPC 错误")
                    .to_string();
                let data = err.get("data").cloned().filter(|v| !v.is_null());
                return Err(EgmcError::protocol(code, message_text, data, phase));
            }
            if let Some(result) = msg_obj.get("result") {
                return Ok(Some((result.clone(), message)));
            }
            return Err(EgmcError::parse(
                format!("id={id} 的响应既无 result 也无 error"),
                phase,
            ));
        }
        Err(EgmcError::new(
            "protocol",
            format!("服务器未返回 id={id} 的响应（method={method}）"),
        )
        .with_phase(phase))
    }

    async fn exchange_notification(
        &self,
        method: &str,
        params: Value,
        phase: &'static str,
    ) -> Result<(), EgmcError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(EgmcError::closed().with_phase(phase));
        }
        let _guard = self.io_lock.lock().await;
        let (session_id, protocol_version) = {
            let st = self
                .state
                .lock()
                .map_err(|_| EgmcError::internal("session state lock poisoned"))?;
            (st.session_id.clone(), st.protocol_version.clone())
        };
        let mut envelope = json!({ "jsonrpc": "2.0", "method": method });
        if !params.is_null() {
            envelope["params"] = params;
        }
        let _ = self
            .transport_post(
                &envelope,
                session_id.as_deref(),
                protocol_version.as_deref(),
                None,
                phase,
            )
            .await?;
        Ok(())
    }

    async fn transport_post(
        &self,
        envelope: &Value,
        session_id: Option<&str>,
        protocol_version: Option<&str>,
        expected_id: Option<i64>,
        phase: &'static str,
    ) -> Result<Vec<Value>, EgmcError> {
        type TimeoutOutcome =
            Result<Result<(Option<String>, Vec<Value>), HostError>, tokio::time::error::Elapsed>;
        let timeout = Duration::from_millis(self.timeout_ms);
        let result: TimeoutOutcome = match &self.transport {
            Transport::Http(http) => {
                let fut = http.post(envelope, session_id, protocol_version, expected_id);
                tokio::time::timeout(timeout, fut)
                    .await
                    .map(|r| r.map(|pr| (pr.session_id, pr.messages)))
            }
            Transport::Stdio(stdio) => {
                let fut = stdio.post(envelope, expected_id);
                tokio::time::timeout(timeout, fut)
                    .await
                    .map(|r| r.map(|msgs| (None, msgs)))
            }
        };
        match result {
            Err(_) => Err(EgmcError::timeout(phase, self.timeout_ms)),
            Ok(Err(e)) => Err(EgmcError::from_host(e, phase)),
            Ok(Ok((new_session_id, messages))) => {
                if let Some(sid) = new_session_id.filter(|s| !s.is_empty()) {
                    let mut st = self
                        .state
                        .lock()
                        .map_err(|_| EgmcError::internal("session state lock poisoned"))?;
                    st.session_id = Some(sid);
                }
                Ok(messages)
            }
        }
    }
}

impl std::fmt::Debug for EgmcClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EgmcClient")
            .field(
                "transport",
                &match self.transport {
                    Transport::Http(_) => "http",
                    Transport::Stdio(_) => "stdio",
                },
            )
            .field("connected", &self.is_connected())
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

fn normalize_arguments(arguments: Value, phase: &'static str) -> Result<Value, EgmcError> {
    match arguments {
        Value::Null => Ok(json!({})),
        Value::Object(_) => Ok(arguments),
        _ => Err(EgmcError::invalid_argument(format!(
            "{phase} 的 arguments 必须是 JSON 对象或 null"
        ))
        .with_phase(phase)),
    }
}
