//! stdio transport integration test (spawns a tiny Python MCP stdio mock).

use egmc_core::{EgmcClient, EgmcStdioConfig};
use serde_json::{Value, json};
use std::process::Command;

const MOCK_SCRIPT: &str = r#"
import sys, json

def send(obj):
    sys.stdout.write(json.dumps(obj, separators=(",", ":")) + "\n")
    sys.stdout.flush()

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    method = msg.get("method")
    mid = msg.get("id")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {
            "protocolVersion": "2025-06-18",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "stdio-mock", "version": "0.1.0"}
        }})
    elif method == "notifications/initialized":
        pass
    elif method == "tools/list":
        send({"jsonrpc": "2.0", "id": mid, "result": {"tools": [
            {"name": "echo", "description": "echo tool", "inputSchema": {"type": "object"}}
        ]}})
    elif method == "tools/call":
        args = msg.get("params", {}).get("arguments", {})
        send({"jsonrpc": "2.0", "id": mid, "result": {
            "content": [{"type": "text", "text": "stdio-ok"}],
            "structuredContent": {"echo": args.get("text")},
            "isError": False
        }})
    elif method == "ping":
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    else:
        send({"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": "method not found"}})
"#;

fn python3_available() -> bool {
    Command::new("python3")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[tokio::test]
async fn stdio_round_trip() {
    if !python3_available() {
        eprintln!("skip: python3 not available");
        return;
    }
    let cfg = EgmcStdioConfig::new("python3").with_args(["-u", "-c", MOCK_SCRIPT]);
    let client = EgmcClient::connect_stdio(cfg).await.unwrap();
    assert!(client.is_connected());
    assert_eq!(client.server_info().unwrap().name, "stdio-mock");
    assert!(client.capabilities().unwrap().tools());
    assert!(client.session_id().is_none());

    let tools = client.list_tools().await.unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "echo");

    let res = client
        .call_tool("echo", json!({"text": "hi"}))
        .await
        .unwrap();
    assert!(!res.is_error);
    assert_eq!(res.structured_content.unwrap()["echo"], "hi");

    client.ping().await.unwrap();

    let err = client.call_raw("nope", Value::Null).await.unwrap_err();
    assert_eq!(err.code(), "protocol");
    assert_eq!(err.rpc_code(), Some(-32601));

    client.close().await.unwrap();
}

#[tokio::test]
async fn stdio_oversized_line_surfaces_response_too_large() {
    if !python3_available() {
        eprintln!("skip: python3 not available");
        return;
    }
    let script = r#"
import sys
sys.stdin.readline()
sys.stdout.write("x" * 4096 + "\n")
sys.stdout.flush()
"#;
    let mut cfg = EgmcStdioConfig::new("python3").with_args(["-u", "-c", script]);
    cfg.max_response_bytes = 256;
    let err = EgmcClient::connect_stdio(cfg).await.unwrap_err();
    assert_eq!(err.code(), "response_too_large");
    assert_eq!(err.phase(), Some("initialize"));
}

#[tokio::test]
async fn stdio_process_exit_surfaces_transport_error() {
    if !python3_available() {
        eprintln!("skip: python3 not available");
        return;
    }
    let cfg = EgmcStdioConfig::new("python3").with_args(["-c", "import sys; sys.exit(3)"]);
    let err = EgmcClient::connect_stdio(cfg).await.unwrap_err();
    assert_eq!(err.code(), "transport");
    assert_eq!(err.phase(), Some("initialize"));
}

#[tokio::test]
async fn stdio_invalid_config() {
    let cfg = EgmcStdioConfig::new("  ");
    let err = EgmcClient::connect_stdio(cfg).await.unwrap_err();
    assert_eq!(err.code(), "config");
    let cfg = EgmcStdioConfig::new("python3").with_env("BAD=KEY", "v");
    let err = EgmcClient::connect_stdio(cfg).await.unwrap_err();
    assert_eq!(err.code(), "config");
}
