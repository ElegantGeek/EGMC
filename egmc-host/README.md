# egmc-host

> EGMC 传输层 crate（0.1.1，Apache-2.0）：只搬运 JSON-RPC 信封，不理解 MCP 方法语义。

- `src/http.rs`：Streamable HTTP 传输（hyper + hyper-rustls/ring + webpki roots；JSON / SSE 响应；`Mcp-Session-Id` / `MCP-Protocol-Version` / Bearer / 自定义请求头；`max_response_bytes` 上限；HTTP 状态映射；`DELETE` 会话终止）；
- `src/sse.rs`：增量 `text/event-stream` 解析器（多行 `data:`、空预热事件跳过、注释忽略、CRLF 跨 chunk、尾事件冲刷、事件大小限制）；
- `src/stdio.rs`：子进程换行分隔 JSON-RPC 传输（`stderr` 后台丢弃、EOF / 超限 / 非法行明确报错）；
- `HostError`：`code` / `message` / `http_status` / `rpc_code`。

TLS 采用 rustls + ring + webpki 根证书，不依赖系统证书库，可交叉编译至 Android `arm64-v8a`。细节见 [../docs/TRANSPORT.md](../docs/TRANSPORT.md)。

## 测试

`cargo test -p egmc-host --offline`：SSE 解析单测 6 例。