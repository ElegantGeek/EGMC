---
name: egmc
description: "V1.0.2 · EGMC：只对接 EGMC 客户端 SDK（Elegant Geek MCP Client 0.1.2，独立组件、无 UI）——egmc-core / egmc-host / egmc-jni 与 Android AAR com.elegantgeek.egmc:egmc 0.1.2 的 Streamable HTTP（JSON/SSE）与 stdio（仅 Rust）、initialize 与 Mcp-Session-Id、tools/resources/prompts/completion/ping 调用、原生结果与错误映射、配置校验、egmc CLI 与构建验收。触发词：EGMC、Elegant Geek MCP Client、egmc、EGMC SDK、EGMC CLI、MCP 客户端 SDK、Android MCP 客户端、接入 MCP 客户端、egmc-core、egmc-jni、Mcp-Session-Id 客户端。仅当任务涉及对接/开发/构建/排查 EGMC 客户端 SDK 时使用；不用于 EGM 服务端 SDK；不用于通用 MCP 协议概念问答；设备连通/端口治理按各自独立工具处理。"
metadata:
  version: "1.0.2"
  category: "workflow"
  tags: "egmc, sdk, mcp, client, android, rust"
  owner: "ElegantGeek"
---

# EGMC — Elegant Geek MCP Client SDK v0.1.2（skill V1.0.2）

职责边界：**只对接 EGMC 客户端 SDK**——纯 MCP 客户端组件（连接已有 MCP Server、initialize 与会话、tools/resources/prompts/completion/ping、原始 JSON 入口）；**无 UI / 无示例 App / 无配置持久化 / 无业务工具**。不用于 EGM 服务端 SDK；不用于通用 MCP 协议概念问答；设备连通/端口治理按各自独立工具处理。

## 键

- `R` = EGMC 仓库根；未指定先问，不猜。
- `A` = 目标宿主工程根；未给且只贴代码 → 占位 / 相对路径，落盘改文件先问。
- `V` = SDK 版本，基线 `0.1.2`；`R` 版本更高或事实冲突 → 查 `R` 源码/文档并先更新本 skill。
- `C` = `egmc` CLI：PATH 中有 `egmc` 直接用；否则 `python3 <本 skill 目录>/egmc.py`。仓库命令加 `--repo R` 或先 `cd R`。

## 固定事实（0.1.2）

- **包/基线**：`com.elegantgeek.egmc:egmc:0.1.2`（`R/android/maven` 或 `libs/egmc-0.1.2.aar`）；minSdk 24 / compileSdk 35 / JDK 17；ABI `arm64-v8a`；AAR 已合并 `INTERNET`；POM 依赖 `kotlin-stdlib 2.4.20`（api）；混淆以 AAR `proguard.txt` 为准（保留公共 API、模型类、`EgmcNative` 与 native 方法名）；发布集 `R/dist/` 五件（`EGMC-0.1.2.aar` / `-maven.zip` / `-src.tar.gz` / `EGMC-CHANGELOG-v0.1.2.md` / `EGMC-SHA256SUMS-v0.1.2.txt`）；无安装包、示例或 UI。`C info --json` 可取当前版本/坐标/产物/文档。
- **传输**：Streamable HTTP 为主（Android/Rust 都支持）；stdio 仅 Rust/桌面（`EgmcStdioConfig`）。Android AAR 不提供 stdio。
- **配置（Rust `EgmcClientConfig` / Kotlin `EgmcClient.Builder` / JSON）**：`url` 仅 http/https、禁止内嵌用户名密码 / `#fragment` / 空白与控制字符 / 反斜杠 / 通配符主机（`0.0.0.0` / `::` 不可作为客户端端点，传输层规范化 IDN → punycode）；`bearerToken` 非空且仅可见 ASCII（0x21..=0x7E，禁止空白/控制字符/非 ASCII）；`headers` 不得覆盖协议保留头（Content-Type / Accept / Authorization / Mcp-Session-Id / MCP-Protocol-Version / Host / Content-Length / Transfer-Encoding / Connection / Proxy-Authorization）且不得重复；`timeoutMs` 默认 30000（1..=600000）；`maxResponseBytes` 默认 4 MiB（1..=256 MiB）。JSON 未知字段报错（`code=config`）；同字段 camelCase / snake_case 别名不得同时出现。token / 请求头值 / session id / stdio args 与 env 值不进日志、异常、Debug、status。
- **协议流程**：`connect()` 发 `initialize`（请求协议版本 `2025-06-18`，解析协商后的 protocolVersion / capabilities / serverInfo / instructions）→ 发 `notifications/initialized` → 保存 `Mcp-Session-Id`；后续 HTTP 请求自动带 `Mcp-Session-Id` 与 `MCP-Protocol-Version`；`close()` 发 `DELETE`（2xx/404/405 视为成功），stdio 终止子进程。
- **方法**：`list_tools` / `call_tool` / `list_resources` / `read_resource` / `list_resource_templates` / `list_prompts` / `get_prompt` / `complete` / `ping` / `call_raw`；`list_*` 自动按 `nextCursor` 翻页（上限 1000 页）。
- **结果与错误**：所有类型保留原生 `raw` JSON 与扩展字段；`isError=true` 是工具业务错误（正常返回）；JSON-RPC `error` → `EgmcError` / `EgmcException`（`code=protocol`, `rpcCode`, `data`, `phase`）。错误类别：`config` / `invalid_argument` / `not_connected` / `closed` / `http`（`httpStatus`：401/403/404/406/413/415/429/502/503/504 等）/ `protocol` / `timeout` / `transport` / `parse` / `response_too_large` / `unsupported` / `internal`；`phase` 标识失败阶段（`initialize` / `tools/list` / `tools/call` / `resources/*` / `prompts/*` / `completion/complete` / `ping` / `call_raw` / `close` 等）。
- **线程与明文约束**：Android `connect()` / `close()` / 全部网络方法阻塞且同实例串行，**禁止主线程调用**（后台线程 / IO 协程调用，结果自行切回主线程）；只读属性 getter 不参与调用锁，不被在途网络调用阻塞。AAR 不放开全局明文流量：targetSdk 28+ 宿主连 `http://` 端点（含本机 `http://127.0.0.1:<port>/mcp`）须由宿主自行配置 `android:usesCleartextTraffic="true"` 或限定域名的 network security config，生产建议 `https://`。
- **不做**：UI、Compose、示例 App、配置持久化、业务工具、OAuth、自动重连/重试、静默重建会话、代理、DNS 自动发现、JSON-RPC 批量响应、HTTP GET SSE 独立流、服务端请求自动处理。
- **门面**：Kotlin `EgmcClient`：`isConnected` / `serverInfo` / `capabilities` / `sessionId` + `connect()` / `close()` + 上述方法；`Builder`（`url` 默认空串、`bearerToken=null`、`headers`、`timeoutMs=30_000`、`maxResponseBytes=4*1024*1024`、`build()` 只校验并建句柄不连接）；`EgmcException(message, code, httpStatus, rpcCode, phase)`；`close()` 后调用抛 `closed`，重复 `close()` 幂等。Rust `EgmcClient::connect(cfg)` / `connect_stdio(cfg)` → `close(&self)`（幂等）；`call_raw(&self, method, params)`；`egmc-probe` 与 SDK 同一套协议实现（`C probe` 复用）。

## CLI（`C`）

| 命令 | 作用 | 退出码 |
| --- | --- | --- |
| `C version` | 输出 CLI 版本 | 0 |
| `C info [--json]` | 输出当前 SDK/skill/CLI 版本、AAR 坐标、dist 产物、文档路径 | 0 成功 · 2 找不到仓库 |
| `C preflight [--json]` | 检查仓库文件、Cargo/Gradle/skill/README/CHANGELOG 版本一致、dist 摘要、JDK/Android 环境提示 | 0 通过 · 1 失败 · 2 仓库错误 |
| `C verify [--skip-android]` | 转调 `R/scripts/verify.sh`（全量验收，FAIL=0 为通过） | 脚本退出码 |
| `C build-rust [--abi ABIs]` | 转调 `R/android/build-rust.sh`（可设 ABIS） | 脚本退出码 |
| `C build-android` | 转调 `R/android/gradlew` 的 JVM 测试 / AAR / 本地 maven 任务（offline） | 脚本退出码 |
| `C package` | 转调 `R/scripts/package-release.sh` 生成 dist 五件 | 脚本退出码 |
| `C probe <url> [--token T] [--header K:V]... [--call-tool NAME --args JSON] [--timeout-ms N]` | 独立连接探针：initialize → tools/list → 可选 tools/call，打印 JSON（复用 `egmc-probe`，不打印 token） | 0 通过 · 1 连接/协议失败 · 2 用法 |
| `C validate-config FILE\|- [--json]` | 校验 EGMC 客户端配置 JSON（url/headers/token/timeout/上限；与 SDK 同规则，输出脱敏） | 0 通过 · 1 校验失败 |

## 流程

1. **准入与定场景**：`C info --repo R --json` 取版本/坐标；按需读 `R/README.md`、`docs/SPEC.md`、`docs/CORE-API.md`、`docs/ANDROID-API.md`、`docs/TRANSPORT.md`。出口：`R`、`A`、`V`、传输（HTTP/stdio）与宿主平台明确。
2. **引入 SDK**：
   - Android：`A` 仓库源加 `maven { url = uri("<R>/android/maven") }` 并依赖 `com.elegantgeek.egmc:egmc:0.1.2`（或 `files("libs/egmc-0.1.2.aar")` + 显式 `kotlin-stdlib:2.4.20`）；本地 maven 为空先用 `C build-rust`、`C build-android` 构建；核对 minSdk≥24、compileSdk 35、JDK 17、`abiFilters += "arm64-v8a"`、merged manifest 含 `INTERNET`；连 `http://` 时确认宿主明文 HTTP 配置（否则由宿主加 usesCleartextTraffic / network security config，或改用 https）。
   - Rust：`egmc-core = { path = "<R>/egmc-core" }`（或包版本 0.1.2），需要 tokio 运行时。出口：工程可编译。
3. **配置客户端**：只由宿主传入 `url` / `bearerToken` / `headers` / `timeoutMs` / `maxResponseBytes`；不写死 token/URL/机器路径；token 只能来自宿主配置或安全存储，不进日志/异常/UI 明文；配置 JSON 先用 `C validate-config` 预检。出口：配置校验通过（错误 `code=config` 时不发起连接）。
4. **连接与初始化**：Android 在后台线程调 `connect()`；Rust `EgmcClient::connect(cfg).await`。连接后检查 `serverInfo` / `capabilities` / `sessionId`；确认 `Mcp-Session-Id` 由 SDK 保存并自动回传；`connect()` 失败按错误类别处理（401 查 token、403 查权限/Origin/Host、406 查 Accept/Content-Type、503 查并发/服务状态、timeout 查超时与网络）。出口：`isConnected=true` 且拿到 serverInfo/capabilities。
5. **调用能力**：`listTools` / `callTool` / `listResources` / `readResource` / `listResourceTemplates` / `listPrompts` / `getPrompt` / `complete` / `ping`；需要未封装方法用 `callRaw`（Rust `call_raw`）；按结果模型处理：`isError=true` 是工具业务结果，协议/HTTP/超时/上限/解析错误是异常。出口：调用结果与错误分支明确。
6. **生命周期**：退出/切页释放用 `close()`（幂等，释放会话与原生句柄；HTTP 发 DELETE）；断线/超时/会话过期不自动重试，由宿主决定是否重新 `build`+`connect`；不要在多次调用间复用已 `close` 的客户端。出口：资源已释放、无重复关闭异常。
7. **验证与构建（改 EGMC 仓库/出 SDK 产物时）**：`C build-rust` → `C build-android` → `C package` → `C verify`（或 `C verify --skip-android`）；要求 `verify.sh` FAIL=0；需要连真实 MCP 服务验证时用 `C probe <url> --token T --call-tool NAME --args JSON`。出口：产物落盘且校验通过。
8. **排障**：按下方坑表；未命中查 `R/docs/` 与源码；结论区分已确认/推测/未查完。出口：根因 + 修法 + 复验。
9. **交付**：报改动文件、使用的 `V`、平台/传输、已跑 `C` 命令与结果、未实测项；改过本 skill 一并说明。出口：用户可照单复现。

## 坑（现象 → 根因 → 修法）

| 现象 | 根因 | 修法 |
| --- | --- | --- |
| `NetworkOnMainThreadException` / ANR | Android 主线程调用阻塞 API | `connect()/close()/list*/call*` 全部放后台线程或 IO 协程，结果切回主线程 |
| 真机 HTTP 请求失败：`CLEARTEXT communication ... not permitted` | targetSdk 28+ 默认禁明文，AAR 不放开全局明文 | 宿主配置 `android:usesCleartextTraffic="true"` 或限定目标域名的 network security config；生产改 `https://` |
| `EgmcException(code="config")` | url/token/headers/timeout/maxResponseBytes 不符合校验 | 按固定事实逐项校验；`C validate-config` 预检；token 只能可见 ASCII、不能用保留头名、不要空 token / URL 内嵌凭据；`0.0.0.0` 改用 `127.0.0.1` 等具体可达地址 |
| `code="http", httpStatus=401` | token 错误/缺失 | 核对 `bearerToken` 与服务器 token；401 不回显响应体 |
| `httpStatus=403` | 权限 / Origin / Host 或 token 被拒 | 核对服务端访问策略与 Host/Origin；确认 URL 为实际监听地址 |
| `httpStatus=406` | 服务器不接受 Accept / Content-Type | SDK 固定 `application/json` + `application/json, text/event-stream`；检查请求是否被代理改写 |
| `httpStatus=503` | 服务不可用或并发超限 | 检查服务端状态与并发上限（如 EGM `maxConcurrent`）；宿主自行决定重试/退避（SDK 不重试） |
| `httpStatus=404` | 端点路径不对或会话已过期 | 核对 URL 路径（常见 `/mcp`）；不要静默重建，由宿主重新 connect |
| `code="timeout"` | 请求超过 `timeoutMs` | 调大 `timeoutMs` 或排查网络/服务；查看 `phase` 定位阶段 |
| `code="response_too_large"` | 响应体 / SSE 累计或单事件 / stdio 单行超过 `maxResponseBytes` | 调大上限（1..=256 MiB）或缩小服务端响应；切勿无界放大 |
| `code="parse"` | 响应不是合法 JSON / SSE data 非法 / 结构不符 | 确认服务端是标准 MCP JSON-RPC；查 `phase`；拒绝 JSON-RPC 批量数组响应 |
| `code="protocol"` + `rpcCode` | JSON-RPC error（方法不存在 -32601、参数错 -32602 等）或响应缺失/分页超限 | 看 `rpcCode` / `data` / `phase`；核对方法名、参数结构与服务端 capabilities |
| `code="transport"` | 连接失败 / 读体失败 / stdio 进程退出 / 明文被系统拦截 | 核对地址端口、服务是否启动、TLS 证书（webpki 根）、明文 HTTP 配置、stdio command/args；Android stdio 不支持 |
| `code="closed"` | close 后继续调用 | close 后不得复用客户端；重新 build + connect |
| 工具返回 `isError=true` 却未抛异常 | 工具业务错误的正常结果 | 读 `content` / `structuredContent`；不要按协议错误处理 |
| Android 找不到 `EgmcNative` / `UnsatisfiedLinkError` | 非 `arm64-v8a` 或 native 库被裁剪 | 仅支持 arm64-v8a（或 `ABIS` 重编并同步宿主 abiFilters）；保留 consumer ProGuard 规则 |
| 混淆后 JNI 找不到符号 | `EgmcNative` / native 方法被重命名/裁剪 | 保留 AAR `proguard.txt`（`EgmcNative` + native 方法 keep 规则） |
| `sessionId` 为空或后续请求 400 | 服务器下发 `Mcp-Session-Id` 异常 / 手工拼请求未带会话头 | 用 SDK 连接与调用；确认 `initialize` 响应头被 SDK 捕获；不要绕过 SDK 复用裸 HTTP |
| `C probe` 报找不到 egmc-probe / 二进制过期 | 未构建或早于 SDK 源码 | `C probe` 自动 `cargo build -p egmc-core --bin egmc-probe --offline`（源码更新后自动重建）；或先 `C verify --skip-android` 构建 |
| 构建 `egmc-jni` 缺 NDK / cargo-ndk | 环境缺 Android NDK 或 `cargo-ndk` | 设 `ANDROID_HOME`/`ANDROID_NDK_HOME`，安装 `cargo-ndk`；或设 `--skip-android` 仅验收 Rust 侧 |
| `verify.sh` 版本口径 FAIL | Cargo / Gradle / README / CHANGELOG / skill 版本不同步 | 按 `C preflight --json` 报的项同步；skill 双副本需字节一致 |

## 红线

- 只做 EGMC 客户端 SDK 对接/开发/构建/验收；不把 EGM 服务端 SDK 内容写进 EGMC，不把 EGMC 与外部连接器/配置工具绑定或互相引用；不编造未实测能力，未测标「待实测」。
- 纯 SDK、无任何 UI / Compose / 示例 App：不往 SDK 加页面/控件/示例工程；不内置业务工具；不绑定部署场景；token、URL、headers 全部由宿主传入，SDK 不做配置持久化。
- `connect()/close()` 及全部网络方法禁止在 Android 主线程调用；SDK 不修改宿主网络安全配置（明文 HTTP 由宿主自行放开到目标域）。
- token / 自定义敏感头 / session id / stdio args 与 env 值不写日志、不打印、不进错误信息与 Debug/status；不写死机器路径/token/设备地址。
- 不内置隐式重试、自动重连、静默重建会话或 OAuth；断线/超时/HTTP 错误交给宿主决定；不绕过 SDK 另写一套协议/SSE 实现（探针复用 `egmc-probe`）。
- 版本与 API 事实以 `R` 源码和文档为准；固定事实优先用 `C info/preflight` 取，不凭记忆；0.1.2 未真机实测，Android 验证仅写 JVM 单测/脚本结论。
- 测试本 skill 自身开子代理跑探测/试跑，只带结论回主上下文。