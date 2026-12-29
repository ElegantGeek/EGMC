# egmc-jni

> EGMC JNI 桥（0.1.1，Apache-2.0）：把 `egmc-core` 暴露给 Android / host JVM。

- 17 个导出符号：`Java_com_elegantgeek_egmc_EgmcNative_native{New,Connect,Close,Destroy,IsConnected,ServerInfo,Capabilities,SessionId,ListTools,CallTool,ListResources,ReadResource,ListResourceTemplates,ListPrompts,GetPrompt,CallRaw,Ping}`。
- 跨边界只传 UTF-8 JSON 字符串 + 不透明 `jlong` 句柄；统一信封 `{"ok":true,"data":...}` / `{"ok":false,"error":{code,message,httpStatus,rpcCode,phase,data}}`；不向 JVM 抛原生异常。
- 每个句柄持有独立 tokio 多线程 runtime（1 worker）；句柄表 `LIVE` + `AtomicI64` 防野句柄 / double-destroy；所有 FFI 入口 `catch_unwind`。
- `nativeConnect` / `nativeClose` / 业务方法内部阻塞 `runtime.block_on`，由 Kotlin 侧要求调用方在后台线程执行（禁止主线程）。
- 仅 HTTP 传输（`egmc-core` 的 HTTP API）；stdio 仅 Rust/桌面。

构建：`bash android/build-rust.sh`（host debug cdylib 供 JVM 冒烟 + Android NDK arm64-v8a release 进 AAR）。x86_64 host `libegmc_jni.so` 输出在 `target/debug/`。