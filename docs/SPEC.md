# EGMC 规格说明（SPEC）

> 版本：SDK 0.1.2 · skill V1.0.2 · CLI 1.0.2 · 日期：2026-12-30

## 1. 定位与边界

EGMC（Elegant Geek MCP Client）是一套**独立的 MCP 客户端 SDK 组件**：

- 面向 MCP 客户端 / 接收侧：连接已有 MCP Server，完成初始化、能力发现、工具调用、资源/提示访问与结果解析；
- 核心是 SDK 组件：不是应用、不是 UI、不是业务工具、不绑定具体宿主应用或部署场景；
- 配套 `egmc` skill（对接该 SDK 的接入/开发/排障手册）与 EGMC CLI（把 skill 固定事实、构建验收、配置校验程序化）；
- 独立项目：不引用、不依赖任何外部连接器或配置工具。

三个产物的关系：

```text
EGMC SDK（本体：egmc-core / egmc-host / egmc-jni / Android AAR）
   ├── egmc skill：只教 AI 如何对接 SDK，不复制 SDK 全量实现
   └── egmc CLI：只把 skill 中固定事实 / 构建 / 验收 / 配置校验程序化，不新增第二套协议语义
```

## 2. 命名与版本

| 项 | 值 |
| --- | --- |
| 项目 / 品牌 | EGMC（Elegant Geek MCP Client） |
| Android SDK 坐标 | `com.elegantgeek.egmc:egmc:0.1.2` |
| AAR 文件名 | `EGMC-0.1.2.aar` |
| Rust crate | `egmc-core`、`egmc-host`、`egmc-jni` |
| skill 名称 / 版本 | `egmc` / `V1.0.2` |
| CLI | EGMC CLI 1.0.2（命令 `egmc`） |
| 源码目录 | `EGMC/` |

版本口径：SDK 与 AAR 同版本（0.1.2）；skill 版本独立（1.0.2）；CLI 跟随 skill 版本（1.0.2）；`egmc info --json` 与 `preflight` 核对一致。

## 3. 能力范围

### 3.1 传输

- **Streamable HTTP（主要，Android/Rust 都支持）**：详见 [TRANSPORT.md](TRANSPORT.md)。
- **stdio（Rust/桌面支持）**：换行分隔 JSON-RPC 子进程，Android AAR 仅 HTTP。

### 3.2 协议流程

| 流程 | 行为 |
| --- | --- |
| `initialize` | 请求协议版本 `2025-06-18`、`clientInfo {name:"egmc", version}`、空 capabilities；解析协商后的 `protocolVersion`、`capabilities`、`serverInfo`、`instructions` |
| `notifications/initialized` | `connect()` 内自动发送；失败则 connect 失败 |
| `tools/list` | 自动按 `nextCursor` 翻页（上限 1000 页） |
| `tools/call` | 保留原生 `content` / `structuredContent` / `isError` / 扩展字段；`isError=true` 以正常结果返回 |
| `resources/list` | 自动翻页 |
| `resources/read` | 返回 contents 数组原文与 raw |
| `resources/templates/list` | 自动翻页 |
| `prompts/list` / `prompts/get` | 自动翻页 / 获取提示 |
| `completion/complete` | 能力允许时调用（`ref` 对象 + `argument`） |
| `ping` | 服务端健康检查 |
| `call_raw` | 任意 JSON-RPC 方法原始入口，返回未抽象的 `result` JSON |
| `close` | HTTP：带 `Mcp-Session-Id` 发 `DELETE`（2xx/404/405 视为成功）；stdio：关闭子进程 |

### 3.3 结果模型

- 所有结果类型保留原生 `raw: Value` / `raw: JSONObject`，避免过早抽象丢失协议扩展字段；
- 每类结果同时暴露常用字段的只读投影（如 `Tool.name/description/input_schema/annotations`）；
- **协议错误与工具业务错误区分**：JSON-RPC `error` → `EgmcException(code="protocol", rpcCode, data)`；`CallToolResult.isError=true` → 正常返回且 `isError` 为 true。

## 4. 错误模型

`EgmcError`（Rust）与 `EgmcException`（Kotlin）共享稳定错误类别：

| code | 含义 | 关键字段 |
| --- | --- | --- |
| `config` | 配置校验失败（非法 URL / token / 请求头 / 超时 / 上限） | message |
| `invalid_argument` | 调用参数非法（空 name/uri/method、arguments 非对象） | message, phase |
| `not_connected` | 未完成 connect 或已 close 后调用原生 API | message, phase |
| `closed` | 客户端已关闭后调用 Kotlin API | message, phase |
| `http` | 非 2xx 状态码（401/403/404/406/413/415/429/502/503/504 等明确映射） | httpStatus |
| `protocol` | JSON-RPC error 或响应缺失/分页超限 | rpcCode, data, phase |
| `timeout` | 单次请求超过 `timeoutMs` | phase, message 含 timeoutMs |
| `transport` | 连接失败 / 读体失败 / stdio 进程退出 | phase |
| `parse` | 响应不是合法 JSON / 结构不符 / SSE data 非法 | phase |
| `response_too_large` | 响应体或 SSE 事件超过 `maxResponseBytes` | message 含上限 |
| `unsupported` | 不支持的能力（保留类别） | message |
| `internal` | JNI 句柄非法 / 锁异常 / 原生 panic 捕获 | message |

`phase` 取值：`config`、`initialize`、`initialized`、`tools/list`、`tools/call`、`resources/list`、`resources/read`、`resources/templates/list`、`prompts/list`、`prompts/get`、`completion/complete`、`ping`、`call_raw`、`close`。

**脱敏**：token、自定义请求头值、session id 不出现在错误 message / Debug / status；401/403 响应体不回显；错误响应体最多截取 300 字符。

## 5. 安全与限制

- URL 仅允许 `http://` / `https://`，必须含主机名；禁止内嵌用户名/密码、`#fragment`、空白/控制字符/反斜杠；禁止监听通配符主机 `0.0.0.0` / `::`（不是客户端可达端点，请用具体地址如 `127.0.0.1` / `localhost`）；传输层按 URL 规范规范化（IDN → punycode）；不做 DNS 自动发现。
- JSON 配置同字段的 camelCase 与 snake_case 别名不得同时出现（`code=config`）。
- 自定义请求头：合法 HTTP token 名称、可见 ASCII/tab 值；禁止覆盖协议保留头（`Content-Type`、`Accept`、`Authorization`、`Mcp-Session-Id`、`Mcp-Protocol-Version`、`Host`、`Content-Length`、`Transfer-Encoding`、`Connection`、`Proxy-Authorization`）；禁止重复。
- token：非空、仅可见 ASCII（0x21..=0x7E，禁止空白/控制字符/非 ASCII）；只经 `Authorization: Bearer` 发送。
- 响应上限：默认 4 MiB（`maxResponseBytes`，1..=256 MiB），JSON 整包 / SSE 累计字节 / 单事件均受限。
- 超时：默认 30 s（`timeoutMs`，1..=600 000 ms）。
- 并发：单客户端请求级互斥（串行），保证 session 状态与 SSE 关联简单可靠；初版不做并发上限配置。
- 生命周期：`connect()` 完成 initialize + initialized；`close()` 显式释放；断线、超时、404 会话过期不静默重建、不隐式重试。
- 不做：UI、配置存储、OAuth、代理、自动发现、业务工具、命令执行。

## 6. 仓库与发布

```text
EGMC/
├── egmc-core/ egmc-host/ egmc-jni/    # Rust workspace（0.1.2）
├── android/egmc/                      # Kotlin AAR 模块（minSdk 24 / compileSdk 35 / JDK 17 / arm64-v8a）
├── docs/                              # SPEC / CORE-API / ANDROID-API / TRANSPORT
├── skills/egmc/                       # SKILL.md + egmc.py（零依赖 CLI）
├── scripts/                           # verify.sh / package-release.sh
├── README.md CHANGELOG.md LICENSE
└── dist/                              # 发布集五件（构建后生成）
```

发布集（`dist/` 五件）：

- `EGMC-<版本>.aar`
- `EGMC-<版本>-maven.zip`（本地 maven 坐标目录 + 校验和 + metadata）
- `EGMC-<版本>-src.tar.gz`（单一根 `EGMC/`）
- `EGMC-CHANGELOG-v<版本>.md`
- `EGMC-SHA256SUMS-v<版本>.txt`

本地 maven 只保留当前版本，metadata/校验和完整；发布前 `bash scripts/verify.sh` 必须 FAIL=0；发布后回读远端资产 sha256 校验。

## 7. 测试与验收

- Rust：`egmc-host` SSE 解析单测 6 例；`egmc-core` 集成测试 19 例（HTTP 全流程、JSON/SSE、SSE 命中提前返回与批量数组拒绝、显式 `error:null`、分页、HTTP 状态映射 401/403/404/406/413/415/429/503、超时、响应超限、连接拒绝、初始化失败清理、配置校验与脱敏、URL 规范化、资源/提示/补全/raw 调用、close 404/405/500 语义）+ stdio 5 例（往返、超长行超限、进程退出、超时半行保留、非法配置）；共 30 例 + 1 条 doctest。
- Android：JVM 单测 10 例（模型解析 6、Builder 校验 3（含非 ASCII token 拒绝、`0.0.0.0` 与空白 URL 拒绝）、真实 JNI 冒烟 1：initialize → notifications/initialized → tools/list（分页 + SSE）→ tools/call（成功/isError/JSON-RPC error/未知工具）→ resources / prompts / completion（含错误 phase 与空参数校验）→ ping / callRaw → 401 → 慢请求期间 getter 非阻塞 → close + closed 错误 + 请求头契约）。
- 互操作：与 EGM 0.10.1 真实 MCP Server（Rust）完成 initialize → tools/list → tools/call 验证（开发环境实测记录见 CHANGELOG）。
- `scripts/verify.sh`：版本/文档/双副本/产物/AAR 字节码/JNI 符号/摘要检查。

验收清单：

- [x] 客户端可连接 MCP Server 并完成 initialize
- [x] `Mcp-Session-Id` 正确保存与回传
- [x] HTTP JSON 与 SSE 两种响应都能解析
- [x] `tools/list`、`tools/call` 成功/失败结果保留 `isError`/`structuredContent`
- [x] 401/403/406/503/超时/断线有明确错误
- [x] token 不出现在日志/异常/status
- [x] Android 主线程调用阻塞 API 的约束在文档与 KDoc 明确
- [x] `egmc` skill `egs-lint` PASS，双副本一致
- [x] `egmc` CLI 可独立执行 info/preflight/verify/probe/validate-config
- [x] `verify.sh` FAIL=0，dist 五件校验通过

## 8. 待确认项的初版决策（0.1.2）

| 待确认项 | 初版决策 |
| --- | --- |
| Android AAR 是否支持 stdio | 仅 HTTP；stdio 留给 Rust/桌面 |
| 是否支持 OAuth / 动态 token 刷新 | 仅 Bearer / 自定义 headers，不内置 OAuth |
| 是否内置自动重连/重试 | 不内置，返回明确错误由宿主决定 |
| CLI `probe` 实现方式 | 复用 Rust 探针二进制 `egmc-probe`（与 SDK 同一套协议实现） |
| 项目仓库与发布节奏 | 独立 GitHub 仓库 `ElegantGeek/EGMC`，首发 v0.1.0（当前 v0.1.2） |