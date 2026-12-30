//! Client configuration + strict validation.
//!
//! 配置只由宿主传入，不做任何自动发现 / 持久化。JSON 形态：
//! `{ "url": "...", "bearerToken": "...", "headers": {...}, "timeoutMs": 30000, "maxResponseBytes": 4194304 }`

use std::fmt;

use egmc_host::http::HostHttpConfig;
use egmc_host::stdio::HostStdioConfig;
use serde_json::{Map, Value, json};
use url::Url;

use crate::error::EgmcError;

pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_TIMEOUT_MS: u64 = 600_000;
pub const MAX_RESPONSE_BYTES_LIMIT: usize = 256 * 1024 * 1024;

/// Headers owned by the protocol / transport; custom headers may not override them.
const RESERVED_HEADERS: &[&str] = &[
    "content-type",
    "accept",
    "authorization",
    "mcp-session-id",
    "mcp-protocol-version",
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "proxy-authorization",
];

/// Streamable HTTP client configuration.
///
/// ```
/// use egmc_core::EgmcClientConfig;
/// let cfg = EgmcClientConfig::new("http://127.0.0.1:8080/mcp");
/// assert_eq!(cfg.timeout_ms, 30_000);
/// assert_eq!(cfg.max_response_bytes, 4 * 1024 * 1024);
/// ```
#[derive(Clone)]
pub struct EgmcClientConfig {
    pub url: String,
    pub bearer_token: Option<String>,
    pub headers: Vec<(String, String)>,
    pub timeout_ms: u64,
    pub max_response_bytes: usize,
}

impl Default for EgmcClientConfig {
    fn default() -> Self {
        Self {
            url: String::new(),
            bearer_token: None,
            headers: Vec::new(),
            timeout_ms: DEFAULT_TIMEOUT_MS,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
        }
    }
}

impl fmt::Debug for EgmcClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EgmcClientConfig")
            .field("url", &self.url)
            .field("bearer_token", &self.bearer_token.as_ref().map(|_| "***"))
            .field(
                "headers",
                &self
                    .headers
                    .iter()
                    .map(|(k, _)| k.as_str())
                    .collect::<Vec<_>>(),
            )
            .field("timeout_ms", &self.timeout_ms)
            .field("max_response_bytes", &self.max_response_bytes)
            .finish()
    }
}

impl EgmcClientConfig {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            ..Self::default()
        }
    }

    pub fn with_bearer_token(mut self, token: impl Into<String>) -> Self {
        self.bearer_token = Some(token.into());
        self
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    pub fn with_max_response_bytes(mut self, max_response_bytes: usize) -> Self {
        self.max_response_bytes = max_response_bytes;
        self
    }

    /// Validate every field. Errors never echo the bearer token or header values.
    pub fn validate(&self) -> Result<(), EgmcError> {
        validate_url(&self.url)?;
        if let Some(token) = &self.bearer_token {
            validate_token(token)?;
        }
        let mut seen = std::collections::HashSet::new();
        for (name, value) in &self.headers {
            validate_header(name, value)?;
            if !seen.insert(name.to_ascii_lowercase()) {
                return Err(EgmcError::config(format!("自定义请求头重复: {name}")));
            }
        }
        validate_limits(self.timeout_ms, self.max_response_bytes)?;
        Ok(())
    }

    /// Parse and validate the JSON config form (camelCase keys; snake_case aliases accepted).
    pub fn from_json_value(value: &Value) -> Result<Self, EgmcError> {
        let obj = value
            .as_object()
            .ok_or_else(|| EgmcError::config("配置 JSON 顶层必须是对象"))?;
        for key in obj.keys() {
            match key.as_str() {
                "url" | "bearerToken" | "bearer_token" | "headers" | "timeoutMs" | "timeout_ms"
                | "maxResponseBytes" | "max_response_bytes" => {}
                other => {
                    return Err(EgmcError::config(format!(
                        "配置 JSON 含未知字段: {other}（允许 url/bearerToken/headers/timeoutMs/maxResponseBytes）"
                    )));
                }
            }
        }
        for (camel, snake) in [
            ("bearerToken", "bearer_token"),
            ("timeoutMs", "timeout_ms"),
            ("maxResponseBytes", "max_response_bytes"),
        ] {
            if obj.contains_key(camel) && obj.contains_key(snake) {
                return Err(EgmcError::config(format!(
                    "配置 JSON 同时出现 {camel} 与 {snake}，请只保留一个"
                )));
            }
        }
        let url = obj
            .get("url")
            .ok_or_else(|| EgmcError::config("配置 JSON 缺少 url"))?
            .as_str()
            .ok_or_else(|| EgmcError::config("url 必须是字符串"))?
            .to_string();
        let token_value = obj.get("bearerToken").or_else(|| obj.get("bearer_token"));
        let bearer_token = match token_value {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => return Err(EgmcError::config("bearerToken 必须是字符串或 null")),
        };
        let mut headers = Vec::new();
        if let Some(h) = obj.get("headers") {
            match h {
                Value::Null => {}
                Value::Object(map) => {
                    for (k, v) in map {
                        let vs = v.as_str().ok_or_else(|| {
                            EgmcError::config(format!("请求头 {k} 的值必须是字符串"))
                        })?;
                        headers.push((k.clone(), vs.to_string()));
                    }
                }
                _ => return Err(EgmcError::config("headers 必须是对象（字符串 → 字符串）")),
            }
        }
        let timeout_value = obj.get("timeoutMs").or_else(|| obj.get("timeout_ms"));
        let timeout_ms = match timeout_value {
            None | Some(Value::Null) => DEFAULT_TIMEOUT_MS,
            Some(v) => parse_positive_u64(v, "timeoutMs")?,
        };
        let max_value = obj
            .get("maxResponseBytes")
            .or_else(|| obj.get("max_response_bytes"));
        let max_response_bytes = match max_value {
            None | Some(Value::Null) => DEFAULT_MAX_RESPONSE_BYTES,
            Some(v) => parse_positive_usize(v, "maxResponseBytes")?,
        };
        let cfg = Self {
            url,
            bearer_token,
            headers,
            timeout_ms,
            max_response_bytes,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn from_json_str(text: &str) -> Result<Self, EgmcError> {
        let value: Value = serde_json::from_str(text)
            .map_err(|e| EgmcError::config(format!("配置不是合法 JSON: {e}")))?;
        Self::from_json_value(&value)
    }

    /// JSON form with the bearer token redacted — safe for logs / status output.
    pub fn to_redacted_json(&self) -> Value {
        let mut headers = Map::new();
        for (k, _) in &self.headers {
            headers.insert(k.clone(), Value::String("***".to_string()));
        }
        json!({
            "url": self.url,
            "bearerToken": self.bearer_token.as_ref().map(|_| "***"),
            "headers": Value::Object(headers),
            "timeoutMs": self.timeout_ms,
            "maxResponseBytes": self.max_response_bytes,
        })
    }

    /// Host transport config. `url` is normalized (lowercase scheme/host, IDNA punycode,
    /// percent-encoded path) so the HTTP URI layer always receives an ASCII URI.
    pub fn to_host_config(&self) -> HostHttpConfig {
        let url = Url::parse(&self.url)
            .map(|u| u.to_string())
            .unwrap_or_else(|_| self.url.clone());
        HostHttpConfig {
            url,
            bearer_token: self.bearer_token.clone(),
            headers: self.headers.clone(),
            max_response_bytes: self.max_response_bytes,
        }
    }
}

/// stdio 传输配置（Rust / 桌面；Android AAR 仅 HTTP）。
#[derive(Clone)]
pub struct EgmcStdioConfig {
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub timeout_ms: u64,
    pub max_response_bytes: usize,
}

impl fmt::Debug for EgmcStdioConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EgmcStdioConfig")
            .field("command", &self.command)
            .field("args_count", &self.args.len())
            .field(
                "env_keys",
                &self.env.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            )
            .field("timeout_ms", &self.timeout_ms)
            .field("max_response_bytes", &self.max_response_bytes)
            .finish()
    }
}

impl EgmcStdioConfig {
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            args: Vec::new(),
            env: Vec::new(),
            timeout_ms: DEFAULT_TIMEOUT_MS,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
        }
    }

    pub fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn validate(&self) -> Result<(), EgmcError> {
        if self.command.trim().is_empty() {
            return Err(EgmcError::config("stdio command 不能为空"));
        }
        if self.command.contains('\0') {
            return Err(EgmcError::config("stdio command 不能包含 NUL"));
        }
        for arg in &self.args {
            if arg.contains('\0') {
                return Err(EgmcError::config("stdio args 不能包含 NUL"));
            }
        }
        for (k, v) in &self.env {
            if k.is_empty() || k.contains('=') || k.contains('\0') {
                return Err(EgmcError::config("stdio env 变量名非法"));
            }
            if v.contains('\0') {
                return Err(EgmcError::config(format!("stdio env {k} 的值含 NUL")));
            }
        }
        validate_limits(self.timeout_ms, self.max_response_bytes)
    }

    pub fn to_host_config(&self) -> HostStdioConfig {
        HostStdioConfig {
            command: self.command.clone(),
            args: self.args.clone(),
            env: self.env.clone(),
            max_response_bytes: self.max_response_bytes,
        }
    }
}

fn validate_url(raw: &str) -> Result<(), EgmcError> {
    if raw.trim().is_empty() {
        return Err(EgmcError::config("url 不能为空"));
    }
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) || raw.contains('\\') {
        return Err(EgmcError::config("url 不能包含空白、控制字符或反斜杠"));
    }
    let parsed =
        Url::parse(raw).map_err(|e| EgmcError::config(format!("url 不是合法 URL: {e}")))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(EgmcError::config(format!(
                "url 仅支持 http:// 与 https://，实际 scheme={other:?}"
            )));
        }
    }
    let host = parsed.host_str().unwrap_or("");
    if host.is_empty() {
        return Err(EgmcError::config("url 缺少主机名"));
    }
    let host_normalized = host
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if host_normalized == "0.0.0.0" || host_normalized == "::" {
        return Err(EgmcError::config(
            "url 主机不允许监听通配符（0.0.0.0 / ::）；请使用具体可达地址（如 127.0.0.1 或 localhost）",
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(EgmcError::config(
            "url 不允许内嵌用户名/密码；请使用 bearerToken 或自定义请求头",
        ));
    }
    if parsed.fragment().is_some() {
        return Err(EgmcError::config("url 不允许包含 #fragment"));
    }
    Ok(())
}

fn validate_token(token: &str) -> Result<(), EgmcError> {
    if token.is_empty() {
        return Err(EgmcError::config(
            "bearerToken 不能为空字符串（不认证时请使用 null）",
        ));
    }
    if token.chars().any(|c| !c.is_ascii_graphic()) {
        return Err(EgmcError::config(
            "bearerToken 只能包含可见 ASCII 字符（禁止空白、控制字符与非 ASCII）",
        ));
    }
    Ok(())
}

fn is_header_name_token(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

fn validate_header(name: &str, value: &str) -> Result<(), EgmcError> {
    if !is_header_name_token(name) {
        return Err(EgmcError::config(format!(
            "自定义请求头名称非法: {name:?}（只允许 HTTP token 字符）"
        )));
    }
    let lower = name.to_ascii_lowercase();
    if RESERVED_HEADERS.contains(&lower.as_str()) {
        return Err(EgmcError::config(format!(
            "自定义请求头不允许覆盖协议保留头: {name}（请用 bearerToken 或内置请求头）"
        )));
    }
    if value
        .bytes()
        .any(|b| !(0x20..=0x7E).contains(&b) && b != b'\t')
    {
        return Err(EgmcError::config(format!(
            "自定义请求头 {name} 的值非法（只允许可见 ASCII / tab，禁止 CR/LF/控制字符/非 ASCII）"
        )));
    }
    Ok(())
}

fn validate_limits(timeout_ms: u64, max_response_bytes: usize) -> Result<(), EgmcError> {
    if timeout_ms == 0 || timeout_ms > MAX_TIMEOUT_MS {
        return Err(EgmcError::config(format!(
            "timeoutMs 必须在 1..={MAX_TIMEOUT_MS} 之间，实际 {timeout_ms}"
        )));
    }
    if max_response_bytes == 0 || max_response_bytes > MAX_RESPONSE_BYTES_LIMIT {
        return Err(EgmcError::config(format!(
            "maxResponseBytes 必须在 1..={MAX_RESPONSE_BYTES_LIMIT} 之间，实际 {max_response_bytes}"
        )));
    }
    Ok(())
}

fn parse_positive_u64(v: &Value, field: &str) -> Result<u64, EgmcError> {
    let n = v
        .as_u64()
        .ok_or_else(|| EgmcError::config(format!("{field} 必须是非负整数")))?;
    Ok(n)
}

fn parse_positive_usize(v: &Value, field: &str) -> Result<usize, EgmcError> {
    let n = v
        .as_u64()
        .ok_or_else(|| EgmcError::config(format!("{field} 必须是非负整数")))?;
    usize::try_from(n).map_err(|_| EgmcError::config(format!("{field} 超出范围")))
}
