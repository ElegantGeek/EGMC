# egmc-core Rust API（0.1.2）

> crate `egmc-core`（lib 名 `egmc_core`），依赖 `egmc-host`。纯客户端 SDK 内核：协议类型、会话状态机、请求/响应映射、工具/资源/提示 API。

## 1. 配置

### 1.1 `EgmcClientConfig`（Streamable HTTP）

| 字段 | 类型 | 默认 | 说明 |
| --- | --- | --- | --- |
| `url` | `String` | 必填 | 仅 `http://` / `https://`；禁止内嵌用户名密码、`#fragment`、空白/控制字符/反斜杠与通配符主机 `0.0.0.0` / `::`；传输层按 URL 规范规范化（IDN → punycode） |
| `bearer_token` | `Option<String>` | `None` | 非空、仅可见 ASCII（0x21..=0x7E，禁止空白/控制字符/非 ASCII）；仅以 `Authorization: Bearer` 发送 |
| `headers` | `Vec<(String, String)>` | `[]` | 自定义请求头；名称合法、值可见 ASCII；禁止覆盖协议保留头、禁止重复 |
| `timeout_ms` | `u64` | `30_000` | 单次请求超时（1..=600_000 ms） |
| `max_response_bytes` | `usize` | `4 * 1024 * 1024` | 响应体 / SSE 累计与单事件上限（1..=256 MiB） |

构造：`EgmcClientConfig::new(url)` + `.with_bearer_token()` / `.with_header(k, v)` / `.with_timeout_ms()` / `.with_max_response_bytes()`；`Debug` 对 token 脱敏为 `***`，`to_redacted_json()` 输出脱敏 JSON。

### 1.2 JSON 配置（JNI / CLI 共用）

```json
{
  "url": "http://127.0.0.1:8080/mcp",
  "bearerToken": "your-token",
  "headers": { "X-Custom": "value" },
  "timeoutMs": 30000,
  "maxResponseBytes": 4194304
}
```

- `EgmcClientConfig::from_json_str(text)` / `from_json_value(&value)`：校验全部字段；未知字段、类型不符、非法值返回 `EgmcError { code: "config", phase: "config" }`；snake_case 别名（`bearer_token` / `timeout_ms` / `max_response_bytes`）亦可，但同一字段的 camelCase 与 snake_case 不得同时出现。
- `headers` 是对象（字符串 → 字符串）；`bearerToken` 可为 `null`/省略；`egmc validate-config FILE|-` 与 Rust 校验口径一致。

### 1.3 `EgmcStdioConfig`

`EgmcStdioConfig::new(command)` + `.with_args([...])` / `.with_env(k, v)`；字段 `timeout_ms`、`max_response_bytes` 同 HTTP 默认值。仅 Rust / 桌面使用。`Debug` 对 args / env 值脱敏（仅显示 `args_count` 与 env 键名）。

## 2. 客户端

```rust
pub struct EgmcClient { /* ... */ }

impl EgmcClient {
    pub async fn connect(config: EgmcClientConfig) -> Result<Self, EgmcError>;
    pub async fn connect_stdio(config: EgmcStdioConfig) -> Result<Self, EgmcError>;
    pub async fn close(&self) -> Result<(), EgmcError>;

    pub fn is_connected(&self) -> bool;
    pub fn server_info(&self) -> Option<ServerInfo>;
    pub fn capabilities(&self) -> Option<ServerCapabilities>;
    pub fn protocol_version(&self) -> Option<String>;
    pub fn session_id(&self) -> Option<String>;

    pub async fn list_tools(&self) -> Result<Vec<Tool>, EgmcError>;
    pub async fn call_tool(&self, name: &str, arguments: Value) -> Result<CallToolResult, EgmcError>;
    pub async fn list_resources(&self) -> Result<Vec<Resource>, EgmcError>;
    pub async fn read_resource(&self, uri: &str) -> Result<ReadResourceResult, EgmcError>;
    pub async fn list_resource_templates(&self) -> Result<Vec<ResourceTemplate>, EgmcError>;
    pub async fn list_prompts(&self) -> Result<Vec<Prompt>, EgmcError>;
    pub async fn get_prompt(&self, name: &str, arguments: Value) -> Result<GetPromptResult, EgmcError>;
    pub async fn complete(&self, ref_value: Value, argument_name: &str, argument_value: &str) -> Result<CompleteResult, EgmcError>;
    pub async fn ping(&self) -> Result<(), EgmcError>;
    pub async fn call_raw(&self, method: &str, params: Value) -> Result<Value, EgmcError>;
}
```

约定：

- `connect()` 完成 `initialize` + `notifications/initialized` 并保存 `Mcp-Session-Id`；`DEFAULT_PROTOCOL_VERSION = "2025-06-18"`，以服务器协商结果为准。
- `call_tool(name, arguments)`：`arguments` 允许 `null`（归一化为 `{}`）或 JSON 对象；非对象返回 `invalid_argument`。`isError=true` 以 `Ok(CallToolResult)` 返回。
- `list_*` 自动跟随 `nextCursor` 翻页（上限 1000 页，超限返回 `protocol` 错误）；`complete` 的 `argument_name` 为空白时返回 `invalid_argument@completion/complete`。
- `close(&self)`：幂等；HTTP 带 session id 发 `DELETE`，状态 2xx/404/405 视为关闭成功，其余返回 `http` 错误；stdio 终止子进程。不返回不可控的异步清理。
- 同一客户端内所有请求由内部互斥串行化（请求级互斥）+ 每次 `timeout_ms` 超时。

## 3. 结果类型（全部保留 `raw`）

| 类型 | 主要字段 | raw 访问 |
| --- | --- | --- |
| `ServerInfo` | `name`, `version`, `title`, `protocol_version`, `instructions` | `.raw()` |
| `ServerCapabilities` | `raw` + `tools()` / `resources()` / `prompts()` / `logging()` / `completions()` | `.raw()` |
| `Tool` | `name`, `title`, `description`, `input_schema`, `output_schema`, `annotations` | `.raw()` |
| `CallToolResult` | `content: Vec<Value>`, `structured_content`, `is_error` | `.raw()` |
| `Resource` | `uri`, `name`, `title`, `description`, `mime_type` | `.raw()` |
| `ResourceTemplate` | `uri_template`, `name`, `title`, `description`, `mime_type` | `.raw()` |
| `ReadResourceResult` | `contents: Vec<Value>` | `.raw()` |
| `Prompt` | `name`, `title`, `description`, `arguments: Vec<Value>` | `.raw()` |
| `GetPromptResult` | `description`, `messages: Vec<Value>` | `.raw()` |
| `CompleteResult` | `completion: Value` | `.raw()` |

## 4. 错误

`EgmcError`：

```rust
use egmc_core::EgmcError;
let e: EgmcError = /* ... */;
let _ = (e.code(), e.message(), e.http_status(), e.rpc_code(), e.data(), e.phase());
let _json = e.to_json();
```

- `code()` 返回 `&'static str`：`config` / `invalid_argument` / `not_connected` / `closed` / `http` / `protocol` / `timeout` / `transport` / `parse` / `response_too_large` / `unsupported` / `internal`；`config` 错误带 `phase=config`。
- `Display` 输出 `"<code>@<phase>: <message>"`（无 phase 时 `"<code>: <message>"`）；`Debug` 与消息不含 token / 自定义头值。

## 5. 独立探针 `egmc-probe`

```bash
egmc-probe <url> [--token T] [--header K:V]... [--call-tool NAME --args JSON] \
  [--timeout-ms N] [--max-response-bytes N]
```

- 成功：stdout 输出 JSON（`ok`、`url`、`hasSessionId`、`protocolVersion`、`serverInfo`、`capabilities`、`tools`、可选 `toolResult`），退出 0；
- 失败：stderr 输出 `{"ok":false,"error":{...}}`，退出 1（连接/协议）或 2（用法）。不打印 token / 请求头值。

## 6. 示例

```rust
use egmc_core::{EgmcClient, EgmcClientConfig};
use serde_json::json;

let client = EgmcClient::connect(
    EgmcClientConfig::new("http://127.0.0.1:8080/mcp")
        .with_bearer_token("token")
        .with_timeout_ms(10_000),
).await?;
let tools = client.list_tools().await?;
for t in &tools { println!("{}: {:?}", t.name, t.description); }
let r = client.call_tool("echo", json!({"text": "hi"})).await?;
if r.is_error { eprintln!("tool returned isError: {:?}", r.content); }
let raw = client.call_raw("ping", serde_json::Value::Null).await?;
println!("{raw}");
client.close().await?;
```