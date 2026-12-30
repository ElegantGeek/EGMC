# EGMC — Elegant Geek MCP Client

> 独立的 MCP 客户端 SDK 组件：Rust 内核（`egmc-core` / `egmc-host` / `egmc-jni`）+ Android AAR（`com.elegantgeek.egmc:egmc`）+ 对接 skill `egmc` + 程序化 CLI `egmc`。
>
> 当前版本：**SDK 0.1.2** · skill **V1.0.2** · EGMC CLI **1.0.2**

## 定位与边界

- **是什么**：面向 MCP 客户端 / 接收侧——连接已有 MCP Server（Streamable HTTP 为主，Rust/桌面支持 stdio），完成 `initialize` 协议协商与 `Mcp-Session-Id` 会话管理，调用 tools / resources / resource templates / prompts / completion / ping，并保留原生 JSON 结果（`isError` / `structuredContent` / 扩展字段）。
- **不是什么**：不是 MCP Server SDK（那是 EGM）；不提供 UI / Compose / 示例 App；不内置业务工具；不绑定宿主应用或部署场景；不依赖任何外部连接器或配置工具，EGMC 是独立项目。
- **三个产物**：SDK 是本体；`egmc` skill 只教 AI 如何对接 SDK；`egmc` CLI 把 skill 中固定事实、构建验收与配置校验程序化。

## 仓库结构

```text
EGMC/
├── egmc-core/          # MCP Client 内核：协议类型、会话状态机、请求/响应映射、API、egmc-probe
├── egmc-host/          # 传输层：Streamable HTTP / SSE / stdio、请求头、响应上限与解析
├── egmc-jni/           # JNI 桥接（Android AAR 使用；JSON 字符串 + 不透明句柄）
├── android/
│   ├── build-rust.sh   # host 冒烟 cdylib + Android NDK arm64-v8a 交叉编译
│   └── egmc/           # Kotlin AAR 门面（com.elegantgeek.egmc:egmc）、JVM 单测
├── docs/               # SPEC / CORE-API / ANDROID-API / TRANSPORT
├── skills/egmc/        # SKILL.md + egmc.py（Python 3 标准库零依赖 CLI）
├── scripts/            # verify.sh、package-release.sh
├── dist/               # 发布集产物（构建后生成，不入库）
├── README.md
└── CHANGELOG.md
```

## 能力范围（0.1.2）

- **传输**
  - Streamable HTTP：`POST` JSON-RPC、`Accept: application/json, text/event-stream`、JSON 与 SSE 两种响应、`Mcp-Session-Id` 初始化后保存并随请求携带、`MCP-Protocol-Version` 后续请求携带、Bearer token 与自定义请求头、`DELETE` 会话终止。
  - stdio：Rust / 桌面（换行分隔 JSON-RPC，子进程）；Android AAR 仅提供 HTTP。
- **协议流程**：`initialize`（协议版本协商、`serverInfo` / `capabilities`）→ `notifications/initialized` → `tools/list`、`tools/call`、`resources/list`、`resources/read`、`resources/templates/list`、`prompts/list`、`prompts/get`、`completion/complete`、`ping`、`call_raw`、关闭会话（不封装 `notifications/cancelled` 取消通知）。
- **结果模型**：保留原生 `CallToolResult` / content blocks / `structuredContent` / `isError`，所有类型带 `raw` JSON 访问入口；`isError=true` 是工具业务错误，协议错误抛独立错误类型。
- **安全与限制**
  - token / 自定义敏感头不写日志、不出现在错误信息或 status；
  - URL 只允许 `http://` / `https://`，禁止内嵌用户名密码、空白/控制字符/反斜杠与通配符主机 `0.0.0.0` / `::`；不做 DNS 自动发现；
  - 响应体上限默认 4 MiB（`maxResponseBytes`），超限报 `response_too_large`；
  - 超时默认 30 s（`timeoutMs`）；初版请求级互斥（串行）+ 可配置超时；
  - 不内置隐式重试 / 自动重连 / OAuth；不内置代理；不提供 UI 与配置存储。

## 快速开始（Rust）

```rust
use egmc_core::{EgmcClient, EgmcClientConfig};
use serde_json::json;

let cfg = EgmcClientConfig::new("http://127.0.0.1:8080/mcp")
    .with_bearer_token("your-token")
    .with_timeout_ms(30_000);
let client = EgmcClient::connect(cfg).await?;
let tools = client.list_tools().await?;
let result = client.call_tool("echo", json!({ "text": "hi" })).await?;
println!("isError={} structured={:?}", result.is_error, result.structured_content);
client.close().await?;
```

stdio（Rust / 桌面）：

```rust
use egmc_core::{EgmcClient, EgmcStdioConfig};

let cfg = EgmcStdioConfig::new("npx").with_args(["-y", "@modelcontextprotocol/server-everything"]);
let client = EgmcClient::connect_stdio(cfg).await?;
client.ping().await?;
client.close().await?;
```

## 快速开始（Android AAR）

```kotlin
// settings.gradle.kts
// maven { url = uri("<EGMC>/android/maven") } 或把 AAR 放入 libs/
// implementation("com.elegantgeek.egmc:egmc:0.1.2")

val client = EgmcClient.Builder().apply {
    url = "http://127.0.0.1:8080/mcp"
    bearerToken = "your-token"
    headers["X-Custom"] = "v"
    timeoutMs = 30_000
    maxResponseBytes = 4 * 1024 * 1024
}.build()
Thread {
    try {
        client.connect() // 禁止在主线程调用
        val tools = client.listTools()
        val result = client.callTool("echo", JSONObject().put("text", "hi"))
    } catch (e: EgmcException) {
        // e.code / e.httpStatus / e.rpcCode / e.phase
    } finally {
        client.close()
    }
}.start()
```

- 坐标 `com.elegantgeek.egmc:egmc:0.1.2`；minSdk 24 / compileSdk 35 / JDK 17；ABI `arm64-v8a`；AAR 已合并 `INTERNET`；依赖 `kotlin-stdlib 2.4.20`（api）。
- 明文 HTTP：AAR 不放开全局明文；若 Android 宿主要连 `http://` 端点（targetSdk 28+），需由宿主自行配置 `android:usesCleartextTraffic="true"` 或限定域名的 network security config，生产建议使用 `https://`。
- 详细 API 见 [docs/ANDROID-API.md](docs/ANDROID-API.md)。

## EGMC CLI（`egmc`）

源码位于 `skills/egmc/egmc.py`（Python 3 标准库零依赖），安装软链到 `~/.local/bin/egmc`（或 `python3 <skill 目录>/egmc.py`）：

```bash
egmc info [--json]                 # SDK/skill 版本、坐标、产物、文档路径
egmc preflight [--json]            # 仓库结构、版本口径、JDK/Android 环境、dist 摘要
egmc verify [--skip-android]       # 执行 scripts/verify.sh
egmc build-rust                    # 执行 android/build-rust.sh（host + arm64-v8a）
egmc build-android                 # gradlew 的 JVM 测试 / AAR / 本地 maven 任务
egmc package                       # 执行 scripts/package-release.sh
egmc probe <url> [--token T] [--header K:V]... [--call-tool NAME --args JSON]
egmc validate-config FILE|- [--json]
egmc version
```

所有仓库命令支持 `--repo <EGMC_ROOT>`（默认向上查找或读 `EGMC_ROOT`）。`probe` 调用与 SDK 同一套 Rust 协议实现（`egmc-probe` 二进制），不另写一套逻辑；不打印 token 明文。

## 构建与验收

```bash
bash android/build-rust.sh         # host debug + android arm64-v8a libegmc_jni.so
cd android && ./gradlew :egmc:testDebugUnitTest :egmc:assembleRelease \
    :egmc:publishReleasePublicationToMavenRepository --offline --no-build-cache
bash scripts/verify.sh             # FAIL=0 通过（verify.sh 自带版本/文档/AAR/字节码/摘要检查）
bash scripts/package-release.sh    # 生成 dist/ 五件发布集
```

- 需要：Rust 1.85+、Android SDK（compileSdk 35）、NDK、JDK 17、`cargo-ndk`。
- 发布集（`dist/` 五件）：`EGMC-0.1.2.aar`、`EGMC-0.1.2-maven.zip`、`EGMC-0.1.2-src.tar.gz`、`EGMC-CHANGELOG-v0.1.2.md`、`EGMC-SHA256SUMS-v0.1.2.txt`。

## 文档

- [docs/SPEC.md](docs/SPEC.md) — 规格、边界、错误模型与验收
- [docs/CORE-API.md](docs/CORE-API.md) — Rust `egmc-core` API 与配置 JSON
- [docs/ANDROID-API.md](docs/ANDROID-API.md) — Kotlin AAR API、线程约束与构建
- [docs/TRANSPORT.md](docs/TRANSPORT.md) — Streamable HTTP / SSE / stdio 传输细节
- [egmc-core/README.md](egmc-core/README.md) · [egmc-host/README.md](egmc-host/README.md) · [egmc-jni/README.md](egmc-jni/README.md) · [android/egmc/README.md](android/egmc/README.md)
- [CHANGELOG.md](CHANGELOG.md)

## 限制与不做

- 无 UI / 无 Compose / 无示例 App；无配置持久化、无账号体系；token、URL、headers 全部由宿主传入。
- 不内置 OAuth / 动态 token 刷新（初版仅 Bearer / 自定义 headers）。
- 不内置自动重连 / 重试 / 静默重建会话；断线、超时、HTTP 状态码错误交给宿主决定。
- Android AAR 不提供 stdio；不提供 `sampling` / `roots` / `elicitation` 等客户端侧高级能力的封装（可用 `call_raw` 访问任意协议方法，或由宿主实现）。
- 不内置代理、不做 DNS 自动发现；TLS 使用 rustls + webpki 根证书。

## License

Apache-2.0