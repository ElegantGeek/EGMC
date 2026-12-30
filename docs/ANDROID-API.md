# EGMC Android API（AAR 0.1.2）

> 坐标 `com.elegantgeek.egmc:egmc:0.1.2` · namespace `com.elegantgeek.egmc` · minSdk 24 / compileSdk 35 / JDK 17 · ABI `arm64-v8a` · AAR 已合并 `INTERNET` 权限 · 依赖 `kotlin-stdlib 2.4.20`（api）。

## 1. 引入

```kotlin
// settings.gradle.kts（或根 build.gradle.kts 的 repositories）
maven { url = uri("<EGMC 仓库根>/android/maven") }

// 模块依赖
implementation("com.elegantgeek.egmc:egmc:0.1.2")
```

或直接使用 `libs/egmc-0.1.2.aar`（此时显式加 `kotlin-stdlib:2.4.20` 并保留 AAR 的 consumer ProGuard 规则 `proguard.txt`）。`consumer-rules.pro` 已随 AAR 下发：保留全部公共 API、模型类与 `EgmcNative` / native 方法名。

## 1.1 网络权限与明文 HTTP

AAR 清单已合并 `INTERNET` 权限，SDK 不放开全局明文流量。Android 9+（targetSdk 28+）宿主若要连接 `http://` 端点（含本机 `http://127.0.0.1:<port>/mcp`），需在宿主 App 自行配置 `android:usesCleartextTraffic="true"`，或使用仅放行目标域名的 network security config；生产环境建议使用 `https://`。否则会收到系统 `CLEARTEXT communication ... not permitted` 错误（表现为 `transport` / 连接失败）。SDK 不修改宿主的网络安全配置。

## 2. 线程约束（必须遵守）

`connect()` / `close()` 与全部网络方法都是**阻塞调用**，禁止在 Android 主线程调用（否则会抛出 `NetworkOnMainThreadException` 或阻塞 UI）。请在后台线程 / IO 协程中调用，结果切回主线程刷新 UI。同一实例的公共方法（含 `close()`）内部串行执行；只读属性 `isConnected` / `serverInfo` / `capabilities` / `sessionId` 不参与调用锁，不会被进行中的网络调用阻塞（与 `close()` 并发时安全返回 `false`/`null` 或旧值，不抛异常）：

```kotlin
Thread {
    try {
        client.connect()
        val tools = client.listTools()
        runOnUiThread { /* 更新 UI */ }
    } catch (e: EgmcException) {
        // 观察 e.code / e.httpStatus / e.rpcCode / e.phase
    }
}.start()
```

## 3. 公共 API

```kotlin
class EgmcClient private constructor(...) : AutoCloseable {
    val isConnected: Boolean
    val serverInfo: EgmcServerInfo?
    val capabilities: EgmcCapabilities?
    val sessionId: String?

    fun connect()                                         // 阻塞；禁止主线程；重复调用幂等
    override fun close()                                  // 阻塞；幂等；释放会话与原生句柄

    fun listTools(): List<EgmcTool>                       // tools/list，自动翻页
    fun callTool(name: String, arguments: JSONObject? = null): EgmcToolResult
    fun listResources(): List<EgmcResource>
    fun readResource(uri: String): EgmcResourceContent
    fun listResourceTemplates(): List<EgmcResourceTemplate>
    fun listPrompts(): List<EgmcPrompt>
    fun getPrompt(name: String, arguments: JSONObject? = null): EgmcPromptResult
    fun complete(ref: JSONObject, argumentName: String, argumentValue: String): JSONObject // argumentName 空白抛 invalid_argument
    fun ping()
    fun callRaw(method: String, params: JSONObject? = null): Any?   // 原始 JSON-RPC result
}

class EgmcClient.Builder {
    var url: String = ""
    var bearerToken: String? = null
    var headers: MutableMap<String, String> = mutableMapOf()
    var timeoutMs: Long = 30_000
    var maxResponseBytes: Int = 4 * 1024 * 1024
    fun build(): EgmcClient   // 只校验配置并创建原生句柄，不连接；非法配置抛 EgmcException(code=config)
}
```

### 模型

| 类 | 字段 |
| --- | --- |
| `EgmcServerInfo` | `name`, `version`, `title`, `protocolVersion`, `instructions`, `raw` |
| `EgmcCapabilities` | `raw` + `tools` / `resources` / `prompts` / `logging` / `completions` 布尔属性 |
| `EgmcTool` | `name`, `title`, `description`, `inputSchema`, `outputSchema`, `annotations`, `raw` |
| `EgmcToolResult` | `content: List<JSONObject>`, `structuredContent: JSONObject?`, `isError: Boolean`, `raw` |
| `EgmcResource` | `uri`, `name`, `title`, `description`, `mimeType`, `raw` |
| `EgmcResourceTemplate` | `uriTemplate`, `name`, `title`, `description`, `mimeType`, `raw` |
| `EgmcResourceContent` | `contents: List<JSONObject>`, `raw` |
| `EgmcPrompt` | `name`, `title`, `description`, `arguments: List<JSONObject>`, `raw` |
| `EgmcPromptResult` | `description`, `messages: List<JSONObject>`, `raw` |

### 异常 `EgmcException`

```kotlin
class EgmcException(
    message: String,
    val code: String? = null,       // config / invalid_argument / not_connected / closed / http / protocol / timeout / transport / parse / response_too_large / unsupported / internal
    val httpStatus: Int? = null,    // http 错误时的 HTTP 状态码
    val rpcCode: Int? = null,       // protocol 错误时的 JSON-RPC error.code
    val phase: String? = null,      // initialize / initialized / tools/list / tools/call / ... / close
    cause: Throwable? = null,
) : Exception(message, cause)
```

- `isError=true` 的工具业务结果不会抛异常，正常返回 `EgmcToolResult(isError = true, ...)`；JSON-RPC `error` 抛 `EgmcException(code="protocol", rpcCode=...)`。
- `close()` 后再次调用任何方法抛 `EgmcException(code="closed")`；重复 `close()` 幂等。
- 异常 message / toString 不含 `bearerToken` 与自定义请求头值。

## 4. 快速开始

```kotlin
val client = EgmcClient.Builder().apply {
    url = "http://127.0.0.1:8080/mcp"
    bearerToken = "your-token"
    headers["X-Custom"] = "v"
    timeoutMs = 30_000
    maxResponseBytes = 4 * 1024 * 1024
}.build()

Thread {
    try {
        client.connect()
        println("server=${client.serverInfo?.name} caps.tools=${client.capabilities?.tools}")
        val tools = client.listTools()
        val result = client.callTool("echo", JSONObject().put("text", "hi"))
        if (result.isError) {
            println("tool error: ${result.content}")
        } else {
            println("structured=${result.structuredContent}")
        }
    } catch (e: EgmcException) {
        println("code=${e.code} httpStatus=${e.httpStatus} rpcCode=${e.rpcCode} phase=${e.phase} msg=${e.message}")
    } finally {
        client.close()
    }
}.start()
```

## 5. JNI 桥约（`egmc-jni`）

- 17 个导出符号：`Java_com_elegantgeek_egmc_EgmcNative_native{New,Connect,Close,Destroy,IsConnected,ServerInfo,Capabilities,SessionId,ListTools,CallTool,ListResources,ReadResource,ListResourceTemplates,ListPrompts,GetPrompt,CallRaw,Ping}`。
- 跨边界只传 UTF-8 JSON 字符串 + 不透明 `jlong` 句柄；统一信封 `{"ok":true,"data":...}` / `{"ok":false,"error":{code,message,httpStatus,rpcCode,phase,data}}`；不向 JVM 抛原生异常；所有入口 `catch_unwind`；句柄表防 double-destroy。
- `libegmc_jni.so` 仅 `arm64-v8a`（AAR 内置）。
- Kotlin `close()` 会调用 `nativeClose` 后 `nativeDestroy`，原生 runtime 与句柄立即释放。

## 6. 构建与测试

```bash
# host debug cdylib（JVM 冒烟）+ Android arm64-v8a release（AAR jniLibs）
bash android/build-rust.sh

cd android
./gradlew :egmc:testDebugUnitTest :egmc:assembleRelease \
  :egmc:publishReleasePublicationToMavenRepository --offline --no-build-cache
```

- JVM 单测（10 例）：`EgmcModelsTest`（6）、`EgmcClientBuilderTest`（3）、`JvmSmokeTest`（1，真实 `libegmc_jni.so` + 测试内置 Raw HTTP MCP 服务端全链路，记录 `[smoke] PASS`）。
- `JvmSmokeTest` 需要 `target/debug/libegmc_jni.so` 已构建（`build-rust.sh` 第 1 步）；`java.library.path` 已在 `build.gradle.kts` 配置。
- 本地 maven 输出：`android/maven/com/elegantgeek/egmc/egmc/0.1.2/`（AAR、POM、md5/sha1/sha256/sha512）+ `maven-metadata.xml`。