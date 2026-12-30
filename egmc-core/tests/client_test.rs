//! Integration tests for egmc-core against a real in-process HTTP MCP mock server.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::post;
use egmc_core::{EgmcClient, EgmcClientConfig};
use serde_json::{Value, json};

#[derive(Debug, Clone)]
struct Rec {
    headers: HashMap<String, String>,
    body: Value,
}

struct MockState {
    requests: Mutex<Vec<Rec>>,
    session: Mutex<Option<String>>,
    require_token: Option<String>,
    force_status: Mutex<Option<u16>>,
    delay_ms: AtomicU64,
    sse_mode: AtomicBool,
    sse_trailing_partial: AtomicBool,
    sse_batch_array: AtomicBool,
    fail_initialized: AtomicBool,
    null_error_on_ping: AtomicBool,
    delete_status: AtomicU16,
    big_list: AtomicBool,
}

fn json_response(status: StatusCode, body: &Value, extra: &[(&str, &str)]) -> Response {
    let mut b = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json");
    for (k, v) in extra {
        b = b.header(*k, *v);
    }
    b.body(Body::from(body.to_string())).unwrap()
}

fn sse_response(body: String) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .body(Body::from(body))
        .unwrap()
}

async fn spawn_mock(require_token: Option<&str>) -> (String, Arc<MockState>) {
    let state = Arc::new(MockState {
        requests: Mutex::new(Vec::new()),
        session: Mutex::new(None),
        require_token: require_token.map(str::to_string),
        force_status: Mutex::new(None),
        delay_ms: AtomicU64::new(0),
        sse_mode: AtomicBool::new(false),
        sse_trailing_partial: AtomicBool::new(false),
        sse_batch_array: AtomicBool::new(false),
        fail_initialized: AtomicBool::new(false),
        null_error_on_ping: AtomicBool::new(false),
        delete_status: AtomicU16::new(200),
        big_list: AtomicBool::new(false),
    });
    let app = Router::new()
        .route("/mcp", post(handle_post).delete(handle_delete))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}/mcp"), state)
}

async fn handle_post(
    State(state): State<Arc<MockState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let mut hmap = HashMap::new();
    for (k, v) in headers.iter() {
        if let Ok(s) = v.to_str() {
            hmap.insert(k.as_str().to_ascii_lowercase(), s.to_string());
        }
    }
    let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    state.requests.lock().unwrap().push(Rec {
        headers: hmap.clone(),
        body: parsed.clone(),
    });

    let delay = state.delay_ms.load(Ordering::SeqCst);
    if delay > 0 {
        tokio::time::sleep(Duration::from_millis(delay)).await;
    }
    if let Some(status) = *state.force_status.lock().unwrap() {
        return json_response(
            StatusCode::from_u16(status).unwrap(),
            &json!({"error": "forced status"}),
            &[],
        );
    }
    if let Some(expected) = &state.require_token {
        let want = format!("Bearer {expected}");
        if hmap.get("authorization").map(String::as_str) != Some(want.as_str()) {
            return json_response(
                StatusCode::UNAUTHORIZED,
                &json!({"error": "unauthorized"}),
                &[],
            );
        }
    }
    if hmap.get("content-type").map(String::as_str) != Some("application/json") {
        return json_response(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            &json!({"error": "content-type"}),
            &[],
        );
    }
    let accept = hmap.get("accept").cloned().unwrap_or_default();
    if !accept.contains("application/json") || !accept.contains("text/event-stream") {
        return json_response(StatusCode::NOT_ACCEPTABLE, &json!({"error": "accept"}), &[]);
    }

    let method = parsed.get("method").and_then(Value::as_str).unwrap_or("");
    let id = parsed.get("id").cloned().unwrap_or(Value::Null);
    let params = parsed.get("params").cloned().unwrap_or(Value::Null);

    if method == "initialize" {
        let sid = "sess-1".to_string();
        *state.session.lock().unwrap() = Some(sid.clone());
        let result = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {"tools": {}, "resources": {}, "prompts": {}, "completions": {}},
            "serverInfo": {"name": "mock-egm", "version": "0.0.1", "title": "Mock Server"},
            "instructions": "mock instructions"
        });
        return json_response(
            StatusCode::OK,
            &json!({"jsonrpc": "2.0", "id": id, "result": result}),
            &[("mcp-session-id", &sid)],
        );
    }

    if let Some(sid) = state.session.lock().unwrap().clone() {
        if hmap.get("mcp-session-id").map(String::as_str) != Some(sid.as_str()) {
            return json_response(
                StatusCode::BAD_REQUEST,
                &json!({"error": "missing Mcp-Session-Id"}),
                &[],
            );
        }
        if hmap.get("mcp-protocol-version").map(String::as_str) != Some("2025-06-18") {
            return json_response(
                StatusCode::BAD_REQUEST,
                &json!({"error": "missing MCP-Protocol-Version"}),
                &[],
            );
        }
    }

    if method == "notifications/initialized" {
        if state.fail_initialized.load(Ordering::SeqCst) {
            return json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                &json!({"error": "initialized failed"}),
                &[],
            );
        }
        return Response::builder()
            .status(StatusCode::ACCEPTED)
            .body(Body::empty())
            .unwrap();
    }

    let (result, error): (Option<Value>, Option<Value>) = match method {
        "tools/list" => {
            if state.big_list.load(Ordering::SeqCst) {
                let tools: Vec<Value> = (0..50)
                    .map(|i| {
                        json!({
                            "name": format!("big-{i}"),
                            "description": "x".repeat(100),
                            "inputSchema": {"type": "object"}
                        })
                    })
                    .collect();
                (Some(json!({"tools": tools})), None)
            } else if params.get("cursor").and_then(Value::as_str) == Some("page2") {
                (
                    Some(json!({
                        "tools": [{"name": "beta", "description": "second", "inputSchema": {"type": "object"}}]
                    })),
                    None,
                )
            } else {
                (
                    Some(json!({
                        "nextCursor": "page2",
                        "tools": [{
                            "name": "alpha",
                            "title": "Alpha",
                            "description": "first",
                            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}},
                            "annotations": {"readOnlyHint": true}
                        }]
                    })),
                    None,
                )
            }
        }
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match name {
                "echo" => (
                    Some(json!({
                        "content": [{"type": "text", "text": "echo:ok"}],
                        "structuredContent": {"echo": args.get("text").cloned().unwrap_or(Value::Null)},
                        "isError": false
                    })),
                    None,
                ),
                "fail" => (
                    Some(json!({
                        "content": [{"type": "text", "text": "boom"}],
                        "isError": true
                    })),
                    None,
                ),
                "rpc_error" => (
                    None,
                    Some(json!({"code": -32602, "message": "bad params", "data": {"field": "x"}})),
                ),
                other => (
                    Some(json!({
                        "content": [{"type": "text", "text": format!("tool_not_found: {other}")}],
                        "isError": true
                    })),
                    None,
                ),
            }
        }
        "resources/list" => (
            Some(json!({"resources": [{"uri": "mem://a", "name": "A", "mimeType": "text/plain"}]})),
            None,
        ),
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            (
                Some(json!({"contents": [{"uri": uri, "text": "hello"}]})),
                None,
            )
        }
        "resources/templates/list" => (
            Some(json!({"resourceTemplates": [{"uriTemplate": "mem://{id}", "name": "T"}]})),
            None,
        ),
        "prompts/list" => (
            Some(
                json!({"prompts": [{"name": "greet", "description": "d", "arguments": [{"name": "who"}]}]}),
            ),
            None,
        ),
        "prompts/get" => (
            Some(json!({
                "description": "d",
                "messages": [{"role": "user", "content": {"type": "text", "text": "hi"}}]
            })),
            None,
        ),
        "completion/complete" => (
            Some(json!({"completion": {"values": ["a", "b"], "total": 2}})),
            None,
        ),
        "ping" => (Some(json!({})), None),
        _ => (
            None,
            Some(json!({"code": -32601, "message": format!("method not found: {method}")})),
        ),
    };

    let mut response_obj = match (result, error) {
        (Some(r), _) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        (None, Some(e)) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
        _ => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
    };
    if method == "ping" && state.null_error_on_ping.load(Ordering::SeqCst) {
        response_obj["error"] = Value::Null;
    }

    if state.sse_mode.load(Ordering::SeqCst) {
        if state.sse_batch_array.load(Ordering::SeqCst) {
            let body = format!(
                "event: message\ndata: {}\n\n",
                json!([{"jsonrpc": "2.0", "id": id, "result": {}}])
            );
            return sse_response(body);
        }
        let trailing = if state.sse_trailing_partial.load(Ordering::SeqCst) {
            "data: {not-json"
        } else {
            ""
        };
        let body = format!(
            "event: message\ndata:\n\nevent: message\ndata: {}\n\nevent: message\ndata: {}\n\n{}",
            json!({"jsonrpc": "2.0", "method": "notifications/message", "params": {}}),
            response_obj,
            trailing
        );
        return sse_response(body);
    }
    json_response(StatusCode::OK, &response_obj, &[])
}

async fn handle_delete(State(state): State<Arc<MockState>>, headers: HeaderMap) -> Response {
    let mut hmap = HashMap::new();
    for (k, v) in headers.iter() {
        if let Ok(s) = v.to_str() {
            hmap.insert(k.as_str().to_ascii_lowercase(), s.to_string());
        }
    }
    state.requests.lock().unwrap().push(Rec {
        headers: hmap,
        body: Value::Null,
    });
    let status = state.delete_status.load(Ordering::SeqCst);
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap())
        .body(Body::empty())
        .unwrap()
}

async fn connect(url: &str, state: &Arc<MockState>) -> EgmcClient {
    let cfg = EgmcClientConfig::new(url)
        .with_bearer_token("test-token")
        .with_header("X-Custom", "custom-value")
        .with_timeout_ms(2_000);
    let client = EgmcClient::connect(cfg).await.unwrap();
    assert!(client.is_connected());
    assert_eq!(client.session_id().as_deref(), Some("sess-1"));
    assert!(!state.requests.lock().unwrap().is_empty());
    client
}

#[tokio::test]
async fn connect_happy_path_headers_and_server_info() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let client = connect(&url, &state).await;

    let info = client.server_info().unwrap();
    assert_eq!(info.name, "mock-egm");
    assert_eq!(info.version, "0.0.1");
    assert_eq!(info.title.as_deref(), Some("Mock Server"));
    assert_eq!(info.protocol_version.as_deref(), Some("2025-06-18"));
    assert_eq!(info.instructions.as_deref(), Some("mock instructions"));

    let caps = client.capabilities().unwrap();
    assert!(caps.tools() && caps.resources() && caps.prompts() && caps.completions());
    assert!(!caps.logging());
    assert_eq!(client.protocol_version().as_deref(), Some("2025-06-18"));

    client.ping().await.unwrap();

    let reqs = state.requests.lock().unwrap().clone();
    // initialize, initialized notification, ping
    assert_eq!(reqs.len(), 3);
    assert_eq!(reqs[0].body["method"], "initialize");
    assert_eq!(reqs[1].body["method"], "notifications/initialized");
    assert!(reqs[1].body.get("id").is_none());
    assert_eq!(reqs[2].body["method"], "ping");
    for r in &reqs {
        assert_eq!(
            r.headers.get("authorization").map(String::as_str),
            Some("Bearer test-token")
        );
        assert_eq!(
            r.headers.get("x-custom").map(String::as_str),
            Some("custom-value")
        );
        assert_eq!(
            r.headers.get("content-type").map(String::as_str),
            Some("application/json")
        );
        assert_eq!(
            r.headers.get("accept").map(String::as_str),
            Some("application/json, text/event-stream")
        );
    }
    assert_eq!(
        reqs[2].headers.get("mcp-session-id").map(String::as_str),
        Some("sess-1")
    );
    assert_eq!(
        reqs[2]
            .headers
            .get("mcp-protocol-version")
            .map(String::as_str),
        Some("2025-06-18")
    );

    client.close().await.unwrap();
    let reqs = state.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 4);
    assert_eq!(reqs[3].body, Value::Null); // DELETE
}

#[tokio::test]
async fn list_tools_paginates_all_pages() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let client = connect(&url, &state).await;
    let tools = client.list_tools().await.unwrap();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0].name, "alpha");
    assert_eq!(tools[0].title.as_deref(), Some("Alpha"));
    assert_eq!(tools[0].description.as_deref(), Some("first"));
    assert_eq!(tools[0].input_schema["type"], "object");
    assert!(
        tools[0].raw()["annotations"]["readOnlyHint"]
            .as_bool()
            .unwrap()
    );
    assert_eq!(tools[1].name, "beta");
    let reqs = state.requests.lock().unwrap().clone();
    assert_eq!(reqs[2].body["method"], "tools/list");
    assert!(reqs[2].body["params"].get("cursor").is_none());
    assert_eq!(reqs[3].body["params"]["cursor"], "page2");
    client.close().await.unwrap();
}

#[tokio::test]
async fn sse_response_aggregation_skips_priming_and_notifications() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let client = connect(&url, &state).await;
    state.sse_mode.store(true, Ordering::SeqCst);
    let tools = client.list_tools().await.unwrap();
    assert_eq!(tools.len(), 2);
    let res = client
        .call_tool("echo", json!({"text": "hi"}))
        .await
        .unwrap();
    assert!(!res.is_error);
    assert_eq!(res.structured_content.unwrap()["echo"], "hi");
    assert_eq!(res.content[0]["text"], "echo:ok");
    client.close().await.unwrap();
}

#[tokio::test]
async fn sse_stops_at_matched_response_without_parsing_trailing_partial_data() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let client = connect(&url, &state).await;
    state.sse_mode.store(true, Ordering::SeqCst);
    state.sse_trailing_partial.store(true, Ordering::SeqCst);
    let tools = client.list_tools().await.unwrap();
    assert_eq!(tools.len(), 2);
    client.close().await.unwrap();
}

#[tokio::test]
async fn sse_batch_array_payload_is_rejected_as_parse() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let client = connect(&url, &state).await;
    state.sse_mode.store(true, Ordering::SeqCst);
    state.sse_batch_array.store(true, Ordering::SeqCst);
    let err = client.ping().await.unwrap_err();
    assert_eq!(err.code(), "parse");
    assert_eq!(err.phase(), Some("ping"));
    client.close().await.unwrap();
}

#[tokio::test]
async fn response_with_explicit_null_error_is_treated_as_success() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let client = connect(&url, &state).await;
    state.null_error_on_ping.store(true, Ordering::SeqCst);
    client.ping().await.unwrap();
    client.close().await.unwrap();
}

#[tokio::test]
async fn connect_failure_after_initialize_cleans_up_session() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    state.fail_initialized.store(true, Ordering::SeqCst);
    let cfg = EgmcClientConfig::new(&url).with_bearer_token("test-token");
    let err = EgmcClient::connect(cfg).await.unwrap_err();
    assert_eq!(err.code(), "http");
    assert_eq!(err.http_status(), Some(500));
    assert_eq!(err.phase(), Some("initialized"));
    let reqs = state.requests.lock().unwrap().clone();
    assert_eq!(
        reqs.iter().filter(|r| r.body.is_null()).count(),
        1,
        "失败的 connect 应对已创建会话尽力发送一次 DELETE"
    );
    assert!(reqs.iter().any(|r| r.body["method"] == "initialize"));
    assert!(!reqs.iter().any(|r| r.body["method"] == "tools/list"));
}

#[tokio::test]
async fn call_tool_shapes_and_invalid_arguments() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let client = connect(&url, &state).await;

    let ok = client
        .call_tool("echo", json!({"text": "abc"}))
        .await
        .unwrap();
    assert!(!ok.is_error);
    assert_eq!(ok.structured_content.unwrap()["echo"], "abc");

    let failed = client.call_tool("fail", Value::Null).await.unwrap();
    assert!(failed.is_error);
    assert_eq!(failed.content[0]["text"], "boom");

    let unknown = client.call_tool("nope", json!({})).await.unwrap();
    assert!(unknown.is_error);
    assert_eq!(unknown.content[0]["text"], "tool_not_found: nope");

    let err = client
        .call_tool("echo", json!("not-an-object"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "invalid_argument");
    assert_eq!(err.phase(), Some("tools/call"));

    let err = client.call_tool("  ", json!({})).await.unwrap_err();
    assert_eq!(err.code(), "invalid_argument");
    client.close().await.unwrap();
}

#[tokio::test]
async fn rpc_error_maps_to_protocol_error() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let client = connect(&url, &state).await;
    let err = client.call_tool("rpc_error", json!({})).await.unwrap_err();
    assert_eq!(err.code(), "protocol");
    assert_eq!(err.rpc_code(), Some(-32602));
    assert_eq!(err.phase(), Some("tools/call"));
    assert_eq!(err.message(), "bad params");
    assert_eq!(err.data().unwrap()["field"], "x");
    assert!(!err.to_string().contains("test-token"));
    client.close().await.unwrap();
}

#[tokio::test]
async fn resources_prompts_completion_and_raw() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let client = connect(&url, &state).await;

    let resources = client.list_resources().await.unwrap();
    assert_eq!(resources.len(), 1);
    assert_eq!(resources[0].uri, "mem://a");
    assert_eq!(resources[0].mime_type.as_deref(), Some("text/plain"));

    let read = client.read_resource("mem://a").await.unwrap();
    assert_eq!(read.contents[0]["text"], "hello");
    assert_eq!(read.raw()["contents"][0]["uri"], "mem://a");

    let templates = client.list_resource_templates().await.unwrap();
    assert_eq!(templates.len(), 1);
    assert_eq!(templates[0].uri_template, "mem://{id}");

    let prompts = client.list_prompts().await.unwrap();
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].name, "greet");
    assert_eq!(prompts[0].arguments[0]["name"], "who");

    let got = client
        .get_prompt("greet", json!({"who": "world"}))
        .await
        .unwrap();
    assert_eq!(got.description.as_deref(), Some("d"));
    assert_eq!(got.messages[0]["role"], "user");

    let completion = client
        .complete(json!({"type": "ref/prompt", "name": "greet"}), "who", "w")
        .await
        .unwrap();
    assert_eq!(completion.completion["total"], 2);

    let raw = client.call_raw("ping", Value::Null).await.unwrap();
    assert_eq!(raw, json!({}));

    let err = client
        .call_raw("bad method", Value::Null)
        .await
        .unwrap_err();
    assert_eq!(err.code(), "invalid_argument");
    let err = client.read_resource("").await.unwrap_err();
    assert_eq!(err.code(), "invalid_argument");
    client.close().await.unwrap();
}

#[tokio::test]
async fn sse_tool_result_big_response_exceeds_limit() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let cfg = EgmcClientConfig::new(&url)
        .with_bearer_token("test-token")
        .with_max_response_bytes(1024);
    let client = EgmcClient::connect(cfg).await.unwrap();
    state.big_list.store(true, Ordering::SeqCst);
    let err = client.list_tools().await.unwrap_err();
    assert_eq!(err.code(), "response_too_large");
    assert_eq!(err.phase(), Some("tools/list"));
    client.close().await.unwrap();
}

#[tokio::test]
async fn timeout_maps_to_timeout_error() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let cfg = EgmcClientConfig::new(&url)
        .with_bearer_token("test-token")
        .with_timeout_ms(80);
    let client = EgmcClient::connect(cfg).await.unwrap();
    state.delay_ms.store(400, Ordering::SeqCst);
    let err = client.ping().await.unwrap_err();
    assert_eq!(err.code(), "timeout");
    assert_eq!(err.phase(), Some("ping"));
    assert!(err.message().contains("80"));
    state.delay_ms.store(0, Ordering::SeqCst);
    client.close().await.unwrap();
}

#[tokio::test]
async fn http_status_codes_map_to_http_errors() {
    for status in [401u16, 403, 404, 406, 413, 415, 429, 503] {
        let (url, state) = spawn_mock(Some("test-token")).await;
        *state.force_status.lock().unwrap() = Some(status);
        let err =
            EgmcClient::connect(EgmcClientConfig::new(&url).with_bearer_token("secret-token-xyz"))
                .await
                .unwrap_err();
        assert_eq!(err.code(), "http", "status={status}");
        assert_eq!(err.http_status(), Some(status));
        assert_eq!(err.phase(), Some("initialize"));
        assert!(!err.to_string().contains("secret-token-xyz"));
        assert!(!format!("{:?}", err).contains("secret-token-xyz"));
    }
}

#[tokio::test]
async fn http_401_when_token_wrong() {
    let (url, _state) = spawn_mock(Some("test-token")).await;
    let err = EgmcClient::connect(EgmcClientConfig::new(&url).with_bearer_token("wrong"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "http");
    assert_eq!(err.http_status(), Some(401));
    assert!(!err.message().contains("wrong"));
}

#[tokio::test]
async fn connection_refused_maps_to_transport_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let url = format!("http://127.0.0.1:{port}/mcp");
    let err = EgmcClient::connect(
        EgmcClientConfig::new(&url)
            .with_bearer_token("secret-token-xyz")
            .with_timeout_ms(1_000),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "transport", "err={err}");
    assert_eq!(err.phase(), Some("initialize"));
    assert!(!err.to_string().contains("secret-token-xyz"));
}

#[tokio::test]
async fn close_accepts_405_and_reports_500() {
    let (url, state) = spawn_mock(Some("test-token")).await;
    let client = connect(&url, &state).await;
    state.delete_status.store(405, Ordering::SeqCst);
    client.close().await.unwrap();

    let (url, state) = spawn_mock(Some("test-token")).await;
    let client = connect(&url, &state).await;
    state.delete_status.store(500, Ordering::SeqCst);
    let err = client.close().await.unwrap_err();
    assert_eq!(err.code(), "http");
    assert_eq!(err.http_status(), Some(500));
    assert_eq!(err.phase(), Some("close"));
}

#[tokio::test]
async fn config_errors_fail_before_network() {
    let cases = [
        EgmcClientConfig::new("ftp://127.0.0.1/mcp"),
        EgmcClientConfig::new("http://user:pass@127.0.0.1/mcp"),
        EgmcClientConfig::new("http://127.0.0.1/mcp#frag"),
        EgmcClientConfig::new("http://a b/mcp"),
        EgmcClientConfig::new("http://a\\b/mcp"),
        EgmcClientConfig::new("http://0.0.0.0:8080/mcp"),
        EgmcClientConfig::new("http://[::]/mcp"),
        EgmcClientConfig::new("http://127.0.0.1/mcp").with_bearer_token(""),
        EgmcClientConfig::new("http://127.0.0.1/mcp").with_bearer_token("a b"),
        EgmcClientConfig::new("http://127.0.0.1/mcp").with_bearer_token("a\nb"),
        EgmcClientConfig::new("http://127.0.0.1/mcp").with_bearer_token("令牌"),
        EgmcClientConfig::new("http://127.0.0.1/mcp").with_header("Authorization", "Bearer x"),
        EgmcClientConfig::new("http://127.0.0.1/mcp").with_header("Bad Name", "v"),
        EgmcClientConfig::new("http://127.0.0.1/mcp").with_header("X-A", "line1\r\nline2"),
        EgmcClientConfig::new("http://127.0.0.1/mcp")
            .with_header("X-A", "1")
            .with_header("x-a", "2"),
        EgmcClientConfig::new("http://127.0.0.1/mcp").with_timeout_ms(0),
        EgmcClientConfig::new("http://127.0.0.1/mcp").with_max_response_bytes(0),
    ];
    for cfg in cases {
        let err = EgmcClient::connect(cfg).await.unwrap_err();
        assert_eq!(err.code(), "config", "err={err}");
    }
}

#[tokio::test]
async fn config_parse_json_and_redaction() {
    let cfg = EgmcClientConfig::from_json_str(
        r#"{"url":"http://127.0.0.1:9/mcp","bearerToken":"tok-123","headers":{"X-A":"v"},"timeoutMs":1500,"maxResponseBytes":2048}"#,
    )
    .unwrap();
    assert_eq!(cfg.timeout_ms, 1500);
    assert_eq!(cfg.max_response_bytes, 2048);
    assert_eq!(cfg.headers, vec![("X-A".to_string(), "v".to_string())]);
    let dbg = format!("{cfg:?}");
    assert!(!dbg.contains("tok-123"));
    assert!(dbg.contains("***"));
    let red = cfg.to_redacted_json().to_string();
    assert!(!red.contains("tok-123"));
    assert!(!red.contains("\"v\""));

    assert!(
        EgmcClientConfig::new("https://example.com/mcp")
            .validate()
            .is_ok()
    );
    let err = EgmcClientConfig::new("http://0.0.0.0/mcp")
        .validate()
        .unwrap_err();
    assert!(err.message().contains("0.0.0.0"));
    let err = EgmcClientConfig::from_json_str(r#"{"url":"http://a/mcp","bogus":1}"#).unwrap_err();
    assert_eq!(err.code(), "config");
    let err = EgmcClientConfig::from_json_str(r#"{"url":"http://a/mcp","headers":{"X-A":1}}"#)
        .unwrap_err();
    assert_eq!(err.code(), "config");
    let alias = EgmcClientConfig::from_json_str(
        r#"{"url":"http://a/mcp","bearer_token":"t","timeout_ms":100,"max_response_bytes":512}"#,
    )
    .unwrap();
    assert_eq!(alias.timeout_ms, 100);
    assert_eq!(alias.max_response_bytes, 512);
}

#[test]
fn stdio_config_debug_redacts_args_and_env_values() {
    let cfg = egmc_core::EgmcStdioConfig::new("python3")
        .with_args(["-c", "print('secret-arg')"])
        .with_env("API_KEY", "secret-env-value");
    let dbg = format!("{cfg:?}");
    assert!(!dbg.contains("secret-env-value"));
    assert!(!dbg.contains("secret-arg"));
    assert!(dbg.contains("API_KEY"));
    assert!(dbg.contains("args_count"));
}
