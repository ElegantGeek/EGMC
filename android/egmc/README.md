# EGMC Android SDK（`:egmc`）

> 坐标 `com.elegantgeek.egmc:egmc:0.1.1` · Kotlin AAR 门面 · minSdk 24 / compileSdk 35 / JDK 17 · ABI `arm64-v8a` · 已合并 `INTERNET` 权限。

## 集成

> 明文 HTTP：AAR 不放开全局明文流量；若宿主要连 `http://` 端点（targetSdk 28+），需自行配置 `android:usesCleartextTraffic="true"` 或限定域名的 network security config（生产建议 `https://`）。

```kotlin
maven { url = uri("<EGMC>/android/maven") }
implementation("com.elegantgeek.egmc:egmc:0.1.1")
```

- 依赖：`kotlin-stdlib:2.4.20`（api）；`consumer-rules.pro` 随 AAR `proguard.txt` 下发（保留公共 API、模型、`EgmcNative` 与 native 方法名）。
- 运行时加载 `libegmc_jni.so`（仅 `arm64-v8a`）。其他 ABI 用 `bash android/build-rust.sh` + `ABIS` 环境变量重建。

## 源码结构

- `EgmcClient.kt`：`EgmcClient`、`Builder`、信封解析与业务方法；
- `EgmcModels.kt`：`EgmcServerInfo` / `EgmcCapabilities` / `EgmcTool` / `EgmcToolResult` / `EgmcResource` / `EgmcResourceTemplate` / `EgmcResourceContent` / `EgmcPrompt` / `EgmcPromptResult`；
- `EgmcException.kt`：统一异常（`code` / `httpStatus` / `rpcCode` / `phase`）；
- `EgmcNative.kt`：JNI 桥面对象（17 个符号）。

API 与线程约束详见 [../../docs/ANDROID-API.md](../../docs/ANDROID-API.md)。

## 测试

```bash
./gradlew :egmc:testDebugUnitTest --tests com.elegantgeek.egmc.JvmSmokeTest --offline
```

10 例 JVM 单测：`EgmcModelsTest`（6）、`EgmcClientBuilderTest`（3）、`JvmSmokeTest`（1，真实 JNI + 测试内置 Raw HTTP MCP 服务端全链路，输出 `[smoke] PASS`）。