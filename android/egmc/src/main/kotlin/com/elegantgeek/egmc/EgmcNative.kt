package com.elegantgeek.egmc

/**
 * JNI 桥面对象（内部）。
 *
 * 符号契约（`egmc-jni/src/lib.rs`，共 17 个导出符号）：
 * `Java_com_elegantgeek_egmc_EgmcNative_native{New,Connect,Close,Destroy,IsConnected,ServerInfo,Capabilities,SessionId,ListTools,CallTool,ListResources,ReadResource,ListResourceTemplates,ListPrompts,GetPrompt,CallRaw,Ping}`。
 *
 * 所有返回 String 的方法都返回统一 JSON 信封：
 * `{"ok":true,"data":...}` 或 `{"ok":false,"error":{code,message,httpStatus,rpcCode,phase,data}}`。
 * 跨边界只传 UTF-8 JSON 字符串 + 不透明 jlong 句柄；不向 JVM 抛原生异常。
 */
internal object EgmcNative {
    init {
        // Android：从 jniLibs 加载；host JVM 冒烟：通过 -Djava.library.path 指向 host 编译的 .so
        System.loadLibrary("egmc_jni")
    }

    external fun nativeNew(configJson: String): String
    external fun nativeConnect(handle: Long): String
    external fun nativeClose(handle: Long): String
    external fun nativeDestroy(handle: Long)
    external fun nativeIsConnected(handle: Long): Boolean
    external fun nativeServerInfo(handle: Long): String
    external fun nativeCapabilities(handle: Long): String
    external fun nativeSessionId(handle: Long): String
    external fun nativeListTools(handle: Long): String
    external fun nativeCallTool(handle: Long, name: String, argumentsJson: String?): String
    external fun nativeListResources(handle: Long): String
    external fun nativeReadResource(handle: Long, uri: String): String
    external fun nativeListResourceTemplates(handle: Long): String
    external fun nativeListPrompts(handle: Long): String
    external fun nativeGetPrompt(handle: Long, name: String, argumentsJson: String?): String
    external fun nativeCallRaw(handle: Long, method: String, paramsJson: String?): String
    external fun nativePing(handle: Long): String
}