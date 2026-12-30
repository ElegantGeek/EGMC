# EGMC 传输层说明（TRANSPORT）

> 适用于 `egmc-host` 0.1.2（Streamable HTTP / SSE / stdio）。

## 1. Streamable HTTP

### 1.1 请求

- 方法：`POST <url>`；每请求体一个 JSON-RPC 2.0 对象（请求带 `id`，通知不带 `id`）。
- 固定请求头：
  - `Content-Type: application/json`
  - `Accept: application/json, text/event-stream`
- 鉴权与自定义：
  - `Authorization: Bearer <bearerToken>`（配置了 token 时）
  - 自定义请求头（经配置校验，禁止覆盖协议保留头）
- 会话与版本（initialize 之后自动携带）：
  - `Mcp-Session-Id: <session>`（从 `initialize` 响应头捕获，非空时保存）
  - `MCP-Protocol-Version: <negotiated>`（`initialize` 协商到的协议版本）
- 关闭会话：`DELETE <url>`，携带相同鉴权 / 自定义头 / `Mcp-Session-Id` / `MCP-Protocol-Version`。

### 1.2 响应

| 场景 | 处理 |
| --- | --- |
| `202 Accepted` / `204 No Content` | 无消息体（通知场景） |
| `2xx` + `Content-Type: application/json` | 解析单对象 JSON-RPC 响应；拒绝批量数组（`parse` 错误） |
| `2xx` + `Content-Type: text/event-stream` | 增量 SSE 解析：连续 `data:` 行以 `\n` 连接；空 `data:` 事件（预热）跳过；`:` 注释忽略；`event:`/`id:` 记录；按 JSON-RPC `id` 命中响应后立即停止读取并丢弃剩余流 |
| 非 2xx | 映射为 `http` 错误并携带 `httpStatus`；401/403 不回显响应体；其它状态最多截取 300 字符响应片段 |

HTTP 状态提示：

- `401` 认证失败或未授权（检查 bearerToken）
- `403` 服务器拒绝访问（权限 / Origin / Host / token）
- `404` 端点路径不存在或会话过期
- `405` 方法不允许（`close` 时视为服务器不支持终止，仍视为关闭成功）
- `406` 服务器不接受 `Accept` / `Content-Type`（需 `application/json, text/event-stream`）
- `413` / `415` / `429` / `502` / `503` / `504` 均有对应说明

### 1.3 SSE 解析细则

- 支持 `\n`、`\r\n`、`\r` 行结束，兼容分块边界（CRLF 被 chunk 拆开）。
- `data:` 多行拼接为一条事件 data（`\n` 分隔）；事件 data 必须是合法 JSON 且为单个 JSON-RPC 对象（批量数组返回 `parse` 错误）。
- SSE 中出现非响应消息（例如 `notifications/message`、服务端请求）时跳过；只匹配与当前请求 `id` 相等的响应。
- EOF 时冲刷尾事件（无结尾空行也能解析）。
- 限制：累计读取字节与单事件数据大小均不得超过 `maxResponseBytes`，超限 `response_too_large`；单行长度同样受限。

### 1.4 超时与并发

- 每次请求（含 initialize / notify / close / 全部业务方法）由 `tokio::time::timeout(timeoutMs)` 包裹；超时返回 `timeout`（含 phase 与 timeoutMs）。
- 单客户端请求级互斥（`tokio::sync::Mutex`），所有请求按顺序执行；不对服务端做隐式重试、自动重连或静默重建会话。
- TLS：`hyper-rustls` + `rustls`（ring provider）+ webpki 根证书；同时支持 `http://` 与 `https://`（`https_or_http`）。

## 2. stdio（Rust / 桌面）

- 通过 `EgmcStdioConfig` 显式配置 `command`、`args`、`env`；子进程 `stdin/stdout` 管道，`stderr` 后台丢弃（避免阻塞子进程并防止日志泄露）。
- 消息：每行一个 JSON-RPC 2.0 对象（`\n` 结尾）；请求等待与 `id` 匹配的响应，通知只写入不等待。
- 超时取消时已读半行保留在 pending 缓冲，下一次请求继续读取，流不错位；`stderr` 以固定 4 KiB 缓冲后台排水（不随行无界分配、不打印内容）。
- 无会话头；收到的非匹配消息（通知等）忽略；子进程 EOF / 退出 / 非法 JSON 行 / 超限均返回明确错误（`transport` / `parse` / `response_too_large`）。
- `close()` 关闭 stdin、kill 并回收子进程。
- 初版 Android AAR 不暴露 stdio。

## 3. 限制摘录

- 响应上限默认 4 MiB；请求体无单独上限（由调用参数大小决定）。
- 不支持 JSON-RPC 批量数组响应、HTTP GET SSE 独立流（`GET /mcp`）、服务端主动请求（sampling / roots / elicitation 等）自动处理；需要时宿主可用 `call_raw` 访问扩展方法，或自行扩展。
- 不做 DNS 自动发现、不内置代理、不读系统代理环境变量。