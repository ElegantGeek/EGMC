# egmc-core

> EGMC — Elegant Geek MCP Client 内核 crate（0.1.2，Apache-2.0）。

- `src/config.rs`：`EgmcClientConfig`（HTTP）与 `EgmcStdioConfig` 及严格校验 / JSON 配置解析 / 脱敏输出；
- `src/error.rs`：`EgmcError`（code / message / httpStatus / rpcCode / data / phase）；
- `src/types.rs`：`ServerInfo`、`ServerCapabilities`、`Tool`、`CallToolResult`、`Resource`、`ResourceTemplate`、`ReadResourceResult`、`Prompt`、`GetPromptResult`、`CompleteResult`（全部保留 `raw`）；
- `src/client.rs`：`EgmcClient` 会话状态机与 API（`connect` / `connect_stdio` / `close` / `list_tools` / `call_tool` / `list_resources` / `read_resource` / `list_resource_templates` / `list_prompts` / `get_prompt` / `complete` / `ping` / `call_raw`）；
- `src/bin/egmc-probe.rs`：独立连接探针二进制（CLI `probe` 复用）。

依赖 `egmc-host`（HTTP/SSE/stdio 传输）。完整 API 见 [../docs/CORE-API.md](../docs/CORE-API.md)。

## 测试

```bash
cargo test -p egmc-core --offline
```

- `tests/client_test.rs`：基于 axum 本地 mock server 的集成测试 14 例；
- `tests/stdio_test.rs`：stdio 传输 4 例（往返 / 超长行 / 进程退出 / 非法配置）；
- 1 条 doctest。