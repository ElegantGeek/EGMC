//! egmc-probe — standalone connection probe built on egmc-core.
//!
//! Usage:
//!   `egmc-probe <url> [--token T] [--header K:V]... [--call-tool NAME --args JSON]`
//!   `[--timeout-ms N] [--max-response-bytes N]`
//!
//! Success: prints one JSON object to stdout, exit 0.
//! Failure: prints one JSON error object to stderr, exit 1 (connect/protocol) or 2 (usage).
//! Token and header values are never printed.

use egmc_core::{EgmcClient, EgmcClientConfig};
use serde_json::{Value, json};

struct Args {
    url: String,
    token: Option<String>,
    headers: Vec<(String, String)>,
    call_tool: Option<String>,
    tool_args: Option<Value>,
    timeout_ms: Option<u64>,
    max_response_bytes: Option<usize>,
}

fn usage_error(msg: &str) -> ! {
    eprintln!(
        "{}",
        json!({"ok": false, "error": {"code": "usage", "message": msg}})
    );
    std::process::exit(2);
}

fn parse_args() -> Args {
    let mut it = std::env::args().skip(1);
    let mut url: Option<String> = None;
    let mut token = None;
    let mut headers = Vec::new();
    let mut call_tool = None;
    let mut tool_args: Option<Value> = None;
    let mut timeout_ms = None;
    let mut max_response_bytes = None;

    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--token" => {
                let v = it.next().unwrap_or_else(|| usage_error("--token 缺少值"));
                token = Some(v);
            }
            "--header" => {
                let v = it.next().unwrap_or_else(|| usage_error("--header 缺少值"));
                let Some((k, val)) = v.split_once(':') else {
                    usage_error("--header 必须形如 'Name: Value'");
                };
                headers.push((k.trim().to_string(), val.trim().to_string()));
            }
            "--call-tool" => {
                let v = it
                    .next()
                    .unwrap_or_else(|| usage_error("--call-tool 缺少值"));
                call_tool = Some(v);
            }
            "--args" => {
                let v = it.next().unwrap_or_else(|| usage_error("--args 缺少值"));
                let parsed: Value = serde_json::from_str(&v)
                    .unwrap_or_else(|e| usage_error(&format!("--args 不是合法 JSON: {e}")));
                if !parsed.is_object() {
                    usage_error("--args 必须是 JSON 对象");
                }
                tool_args = Some(parsed);
            }
            "--timeout-ms" => {
                let v = it
                    .next()
                    .unwrap_or_else(|| usage_error("--timeout-ms 缺少值"));
                timeout_ms = Some(
                    v.parse::<u64>()
                        .unwrap_or_else(|_| usage_error("--timeout-ms 必须是正整数")),
                );
            }
            "--max-response-bytes" => {
                let v = it
                    .next()
                    .unwrap_or_else(|| usage_error("--max-response-bytes 缺少值"));
                max_response_bytes = Some(
                    v.parse::<usize>()
                        .unwrap_or_else(|_| usage_error("--max-response-bytes 必须是正整数")),
                );
            }
            "-h" | "--help" => {
                println!(
                    "egmc-probe <url> [--token T] [--header K:V]... [--call-tool NAME --args JSON] [--timeout-ms N] [--max-response-bytes N]"
                );
                std::process::exit(0);
            }
            other if other.starts_with("--") => {
                usage_error(&format!("未知参数: {other}"));
            }
            other => {
                if url.is_some() {
                    usage_error("只接受一个 url 位置参数");
                }
                url = Some(other.to_string());
            }
        }
    }
    if tool_args.is_some() && call_tool.is_none() {
        usage_error("--args 需要与 --call-tool 搭配使用");
    }
    let Some(url) = url else {
        usage_error("缺少 <url> 参数");
    };
    Args {
        url,
        token,
        headers,
        call_tool,
        tool_args,
        timeout_ms,
        max_response_bytes,
    }
}

#[tokio::main]
async fn main() {
    let args = parse_args();
    let mut config = EgmcClientConfig::new(&args.url);
    config.bearer_token = args.token;
    config.headers = args.headers;
    if let Some(t) = args.timeout_ms {
        config.timeout_ms = t;
    }
    if let Some(m) = args.max_response_bytes {
        config.max_response_bytes = m;
    }

    match run(config, args.call_tool, args.tool_args).await {
        Ok(out) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&out).unwrap_or_else(|_| out.to_string())
            );
        }
        Err(err) => {
            eprintln!("{}", json!({"ok": false, "error": err.to_json()}));
            std::process::exit(1);
        }
    }
}

async fn run(
    config: EgmcClientConfig,
    call_tool: Option<String>,
    tool_args: Option<Value>,
) -> Result<Value, egmc_core::EgmcError> {
    let url_display = config.url.clone();
    let client = EgmcClient::connect(config).await?;
    let outcome = async {
        let server_info = client.server_info();
        let capabilities = client.capabilities();
        let protocol_version = client.protocol_version();
        let has_session_id = client.session_id().is_some();

        let tools_raw: Vec<Value> = client
            .list_tools()
            .await?
            .into_iter()
            .map(|t| t.raw)
            .collect();

        let tool_result = match call_tool {
            Some(name) => {
                let result = client
                    .call_tool(&name, tool_args.unwrap_or_else(|| json!({})))
                    .await?;
                Some(result.raw)
            }
            None => None,
        };
        Ok::<_, egmc_core::EgmcError>((
            has_session_id,
            protocol_version,
            server_info,
            capabilities,
            tools_raw,
            tool_result,
        ))
    }
    .await;
    let close_result = client.close().await;
    let (has_session_id, protocol_version, server_info, capabilities, tools_raw, tool_result) =
        outcome?;
    let mut out = json!({
        "ok": true,
        "url": url_display,
        "hasSessionId": has_session_id,
        "protocolVersion": protocol_version,
        "serverInfo": server_info.as_ref().map(|s| s.raw.clone()),
        "capabilities": capabilities.as_ref().map(|c| c.raw.clone()),
        "tools": tools_raw,
    });
    if let Some(tr) = tool_result {
        out["toolResult"] = tr;
    }
    if let Err(e) = close_result {
        out["closeError"] = e.to_json();
    }
    Ok(out)
}
