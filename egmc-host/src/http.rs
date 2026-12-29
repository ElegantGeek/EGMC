//! Streamable HTTP transport (single POST per JSON-RPC message, JSON or SSE response).
//!
//! No implicit retries, no automatic re-initialization: every failure is surfaced to
//! the caller. TLS is rustls + webpki roots (ring provider), which also cross-compiles
//! cleanly for Android arm64-v8a.

use bytes::Bytes;
use http::{HeaderName, HeaderValue, Method, Request, StatusCode, Uri, header};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use serde_json::Value;

use crate::HostError;
use crate::sse::SseParser;

type HttpsClient = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

/// Transport configuration (already validated by egmc-core).
#[derive(Clone)]
pub struct HostHttpConfig {
    pub url: String,
    pub bearer_token: Option<String>,
    pub headers: Vec<(String, String)>,
    pub max_response_bytes: usize,
}

/// Result of one POST exchange.
#[derive(Debug, Clone)]
pub struct PostResult {
    pub status: u16,
    /// `Mcp-Session-Id` response header, when present and non-empty.
    pub session_id: Option<String>,
    /// Parsed JSON-RPC messages (empty for 202/204 notifications).
    pub messages: Vec<Value>,
}

#[derive(Clone)]
pub struct HttpTransport {
    client: HttpsClient,
    uri: Uri,
    custom_headers: Vec<(HeaderName, HeaderValue)>,
    auth_header: Option<HeaderValue>,
    max_response_bytes: usize,
}

impl HttpTransport {
    #[allow(deprecated)]
    pub fn new(config: &HostHttpConfig) -> Result<Self, HostError> {
        let uri: Uri = config
            .url
            .parse()
            .map_err(|e| HostError::config(format!("url 不是合法的 HTTP URI: {e}")))?;
        let scheme = uri.scheme_str().unwrap_or("");
        if scheme != "http" && scheme != "https" {
            return Err(HostError::config(format!(
                "url 仅支持 http:// 与 https://，实际 scheme={scheme:?}"
            )));
        }
        if uri.authority().is_none() {
            return Err(HostError::config("url 缺少主机名"));
        }

        let mut custom_headers = Vec::with_capacity(config.headers.len());
        for (name, value) in &config.headers {
            let hn = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| HostError::config(format!("自定义请求头名称非法: {name:?}")))?;
            let hv = HeaderValue::from_str(value).map_err(|_| {
                HostError::config(format!(
                    "自定义请求头 {name} 的值非法（只允许可见 ASCII，禁止 CR/LF/控制字符）"
                ))
            })?;
            custom_headers.push((hn, hv));
        }

        let auth_header = match config.bearer_token.as_deref() {
            Some(token) if !token.is_empty() => {
                let hv = HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| {
                    HostError::config("bearerToken 含非法字符（禁止 CR/LF/控制字符）")
                })?;
                Some(hv)
            }
            _ => None,
        };

        let connector = HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(rustls::crypto::ring::default_provider())
            .map_err(|e| HostError::config(format!("初始化 TLS 配置失败: {e}")))?
            .https_or_http()
            .enable_http1()
            .build();
        let client = Client::builder(TokioExecutor::new()).build(connector);

        Ok(Self {
            client,
            uri,
            custom_headers,
            auth_header,
            max_response_bytes: config.max_response_bytes,
        })
    }

    fn apply_common_headers(
        &self,
        mut builder: http::request::Builder,
        session_id: Option<&str>,
        protocol_version: Option<&str>,
    ) -> Result<http::request::Builder, HostError> {
        for (name, value) in &self.custom_headers {
            builder = builder.header(name.clone(), value.clone());
        }
        if let Some(auth) = &self.auth_header {
            builder = builder.header(header::AUTHORIZATION, auth.clone());
        }
        if let Some(sid) = session_id.filter(|s| !s.is_empty()) {
            let hv = HeaderValue::from_str(sid)
                .map_err(|_| HostError::config("session id 含非法字符"))?;
            builder = builder.header("mcp-session-id", hv);
        }
        if let Some(ver) = protocol_version.filter(|s| !s.is_empty()) {
            let hv = HeaderValue::from_str(ver)
                .map_err(|_| HostError::config("protocol version 含非法字符"))?;
            builder = builder.header("mcp-protocol-version", hv);
        }
        Ok(builder)
    }

    /// POST one JSON-RPC envelope. When `expected_id` is `Some`, SSE responses are read
    /// incrementally until the response with that id arrives (then the stream is dropped).
    pub async fn post(
        &self,
        body: &Value,
        session_id: Option<&str>,
        protocol_version: Option<&str>,
        expected_id: Option<i64>,
    ) -> Result<PostResult, HostError> {
        let payload = serde_json::to_vec(body)
            .map_err(|e| HostError::new("internal", format!("序列化请求失败: {e}")))?;

        let builder = Request::builder()
            .method(Method::POST)
            .uri(self.uri.clone())
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream");
        let builder = self.apply_common_headers(builder, session_id, protocol_version)?;
        let request = builder
            .body(Full::new(Bytes::from(payload)))
            .map_err(|e| HostError::new("internal", format!("构造 HTTP 请求失败: {e}")))?;

        let response = self
            .client
            .request(request)
            .await
            .map_err(map_hyper_error)?;

        let status = response.status();
        let session_id = header_string(response.headers(), "mcp-session-id");
        let content_type = header_string(response.headers(), "content-type").unwrap_or_default();

        if status == StatusCode::ACCEPTED || status == StatusCode::NO_CONTENT {
            return Ok(PostResult {
                status: status.as_u16(),
                session_id,
                messages: Vec::new(),
            });
        }

        if !status.is_success() {
            let snippet = read_error_snippet(response.into_body(), self.max_response_bytes).await;
            let detail = if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
                || snippet.is_empty()
            {
                String::new() // never echo auth-related bodies
            } else {
                format!("；响应: {snippet}")
            };
            return Err(HostError::http(
                status.as_u16(),
                http_status_message(status.as_u16(), &detail),
            ));
        }

        let messages = if content_type
            .to_ascii_lowercase()
            .contains("text/event-stream")
        {
            read_sse_messages(response.into_body(), self.max_response_bytes, expected_id).await?
        } else {
            let raw = read_body_limited(response.into_body(), self.max_response_bytes).await?;
            let text = String::from_utf8_lossy(&raw);
            if text.trim().is_empty() {
                Vec::new()
            } else {
                let value: Value = serde_json::from_str(&text)
                    .map_err(|e| HostError::parse(format!("HTTP 响应不是合法 JSON: {e}")))?;
                match value {
                    Value::Array(_) => {
                        return Err(HostError::parse(
                            "不支持 JSON-RPC 批量数组响应（期望单个 JSON-RPC 对象）",
                        ));
                    }
                    other => vec![other],
                }
            }
        };

        Ok(PostResult {
            status: status.as_u16(),
            session_id,
            messages,
        })
    }

    /// Best-effort session termination (`DELETE` with `Mcp-Session-Id`).
    pub async fn delete(
        &self,
        session_id: &str,
        protocol_version: Option<&str>,
    ) -> Result<u16, HostError> {
        let builder = Request::builder()
            .method(Method::DELETE)
            .uri(self.uri.clone())
            .header(header::ACCEPT, "application/json");
        let builder = self.apply_common_headers(builder, Some(session_id), protocol_version)?;
        let request = builder
            .body(Full::new(Bytes::new()))
            .map_err(|e| HostError::new("internal", format!("构造 HTTP 请求失败: {e}")))?;
        let response = self
            .client
            .request(request)
            .await
            .map_err(map_hyper_error)?;
        let status = response.status().as_u16();
        let _ = read_error_snippet(response.into_body(), 64 * 1024).await;
        Ok(status)
    }
}

fn header_string(headers: &http::HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn http_status_message(status: u16, detail: &str) -> String {
    let base = match status {
        401 => "HTTP 401 Unauthorized：认证失败或未授权（检查 bearerToken 是否正确）",
        403 => "HTTP 403 Forbidden：服务器拒绝访问（检查权限 / Origin / Host 或 token）",
        404 => "HTTP 404 Not Found：端点路径不存在或会话已过期",
        405 => "HTTP 405 Method Not Allowed：服务器不允许该方法",
        406 => {
            "HTTP 406 Not Acceptable：服务器不接受当前 Accept / Content-Type（需 application/json, text/event-stream）"
        }
        413 => "HTTP 413 Payload Too Large：请求体超过服务器限制",
        415 => "HTTP 415 Unsupported Media Type：请求 Content-Type 不被接受",
        429 => "HTTP 429 Too Many Requests：请求过于频繁",
        502 => "HTTP 502 Bad Gateway：网关错误",
        503 => "HTTP 503 Service Unavailable：服务不可用（可能并发超限或正在关闭）",
        504 => "HTTP 504 Gateway Timeout：网关超时",
        _ => return format!("HTTP {status}{detail}"),
    };
    format!("{base}{detail}")
}

fn map_hyper_error(err: hyper_util::client::legacy::Error) -> HostError {
    let text = err.to_string();
    if err.is_connect() {
        HostError::transport(format!("连接失败: {text}"))
    } else {
        HostError::transport(format!("HTTP 请求失败: {text}"))
    }
}

async fn read_body_limited(mut body: Incoming, limit: usize) -> Result<Vec<u8>, HostError> {
    let mut out = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| HostError::transport(format!("读取响应体失败: {e}")))?;
        if let Some(data) = frame.data_ref() {
            if out.len() + data.len() > limit {
                return Err(HostError::response_too_large(limit));
            }
            out.extend_from_slice(data);
        }
    }
    Ok(out)
}

/// Read at most `min(limit, 4096)` bytes of an error body for diagnostics.
async fn read_error_snippet(mut body: Incoming, limit: usize) -> String {
    let cap = limit.min(4096);
    let mut out = Vec::new();
    while let Some(frame) = body.frame().await {
        let Ok(frame) = frame else { break };
        if let Some(data) = frame.data_ref() {
            let take = (cap - out.len()).min(data.len());
            out.extend_from_slice(&data[..take]);
            if out.len() >= cap {
                break;
            }
        }
    }
    let text = String::from_utf8_lossy(&out);
    let trimmed = text.trim();
    let mut chars: String = trimmed.chars().take(300).collect();
    if trimmed.chars().count() > 300 {
        chars.push('…');
    }
    chars
}

async fn read_sse_messages(
    mut body: Incoming,
    limit: usize,
    expected_id: Option<i64>,
) -> Result<Vec<Value>, HostError> {
    let mut parser = SseParser::new(limit);
    let mut messages: Vec<Value> = Vec::new();
    let mut total = 0usize;
    'outer: loop {
        let frame = body.frame().await;
        match frame {
            None => break,
            Some(Err(e)) => {
                return Err(HostError::transport(format!("读取 SSE 响应失败: {e}")));
            }
            Some(Ok(frame)) => {
                let Some(data) = frame.data_ref() else {
                    continue;
                };
                total += data.len();
                if total > limit {
                    return Err(HostError::response_too_large(limit));
                }
                let events = parser.push(data)?;
                for event in events {
                    let Some(payload) = event.data else { continue };
                    let trimmed = payload.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let value: Value = serde_json::from_str(trimmed)
                        .map_err(|e| HostError::parse(format!("SSE data 不是合法 JSON: {e}")))?;
                    let matches_expected = match expected_id {
                        Some(id) => value.get("id").and_then(Value::as_i64) == Some(id),
                        None => false,
                    };
                    messages.push(value);
                    if matches_expected {
                        break 'outer;
                    }
                }
            }
        }
    }
    for event in parser.finish()? {
        let Some(payload) = event.data else { continue };
        let trimmed = payload.trim();
        if trimmed.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(trimmed)
            .map_err(|e| HostError::parse(format!("SSE data 不是合法 JSON: {e}")))?;
        let matches_expected = match expected_id {
            Some(id) => value.get("id").and_then(Value::as_i64) == Some(id),
            None => false,
        };
        messages.push(value);
        if matches_expected {
            break;
        }
    }
    Ok(messages)
}
