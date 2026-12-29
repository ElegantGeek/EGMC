package com.elegantgeek.egmc

import org.json.JSONArray
import org.json.JSONObject

/**
 * EGMC — Elegant Geek MCP Client（Android AAR 门面）。
 *
 * 阻塞约束：所有网络方法（[connect]、[close]、[listTools]、[callTool]、[listResources]、
 * [readResource]、[listResourceTemplates]、[listPrompts]、[getPrompt]、[complete]、[ping]、
 * [callRaw]）都会阻塞当前线程，**禁止在 Android 主线程调用**；请在后台线程 / IO 协程中调用，
 * 结果自行切回主线程刷新 UI。
 *
 * 生命周期：`Builder.build()` 创建 → [connect] 建立会话（initialize + notifications/initialized）
 * → 业务调用 → [close] 释放会话与原生句柄。客户端不提供 UI、不做配置持久化、不做隐式重试或重连。
 * 不保留 token 明文日志；异常信息不含 bearerToken / 自定义请求头值。
 */
class EgmcClient private constructor(private val handle: Long) : AutoCloseable {
    private val closeLock = Any()

    @Volatile
    private var closed = false

    /** 是否已 connect 且未 close。 */
    val isConnected: Boolean
        get() = !closed && EgmcNative.nativeIsConnected(handle)

    /** 服务器信息（未连接时为 null）。 */
    val serverInfo: EgmcServerInfo?
        get() = optionalObjectData(EgmcNative.nativeServerInfo(handle))?.let { EgmcServerInfo.fromEnvelopeData(it) }

    /** 服务器 capabilities（未连接时为 null）。 */
    val capabilities: EgmcCapabilities?
        get() = optionalObjectData(EgmcNative.nativeCapabilities(handle))?.let { EgmcCapabilities(it) }

    /** 当前 `Mcp-Session-Id`（服务器未下发时为 null）。 */
    val sessionId: String?
        get() {
            if (closed) return null
            val env = parseEnvelopeOrNull(EgmcNative.nativeSessionId(handle)) ?: return null
            if (!env.has("data") || env.isNull("data")) return null
            return env.optString("data")
        }

    /**
     * 建立连接并完成 initialize + notifications/initialized。阻塞调用，禁止主线程调用。
     * 重复 connect 幂等；已 close 时抛 [EgmcException]（code=closed）。
     */
    fun connect() {
        checkOpen("connect")
        parseEnvelope(EgmcNative.nativeConnect(handle))
    }

    /**
     * 关闭会话并释放原生句柄（幂等）。阻塞调用，禁止主线程调用。
     * HTTP 传输会向服务器发送会话终止 DELETE；服务器返回 2xx/404/405 视为已关闭。
     */
    override fun close() {
        synchronized(closeLock) {
            if (closed) return
            var failure: EgmcException? = null
            try {
                parseEnvelope(EgmcNative.nativeClose(handle))
            } catch (e: EgmcException) {
                failure = e
            } finally {
                EgmcNative.nativeDestroy(handle)
                closed = true
            }
            if (failure != null) throw failure
        }
    }

    /** `tools/list`（自动翻页）。阻塞调用，禁止主线程调用。 */
    fun listTools(): List<EgmcTool> {
        checkOpen("tools/list")
        return unwrapArray(EgmcNative.nativeListTools(handle)).let { arr ->
            (0 until arr.length()).mapNotNull { i -> arr.optJSONObject(i)?.let(EgmcTool::fromJson) }
        }
    }

    /**
     * `tools/call`。`isError=true` 的工具业务结果以正常返回值返回（[EgmcToolResult.isError]）；
     * 协议 / 网络 / HTTP 错误抛 [EgmcException]。阻塞调用，禁止主线程调用。
     */
    fun callTool(name: String, arguments: JSONObject? = null): EgmcToolResult {
        checkOpen("tools/call")
        val data = unwrapObject(EgmcNative.nativeCallTool(handle, name, arguments?.toString()))
            ?: throw EgmcException("tools/call 返回空结果", code = "parse", phase = "tools/call")
        return EgmcToolResult.fromJson(data)
    }

    /** `resources/list`（自动翻页）。阻塞调用，禁止主线程调用。 */
    fun listResources(): List<EgmcResource> {
        checkOpen("resources/list")
        return unwrapArray(EgmcNative.nativeListResources(handle)).let { arr ->
            (0 until arr.length()).mapNotNull { i -> arr.optJSONObject(i)?.let(EgmcResource::fromJson) }
        }
    }

    /** `resources/read`。阻塞调用，禁止主线程调用。 */
    fun readResource(uri: String): EgmcResourceContent {
        checkOpen("resources/read")
        val data = unwrapObject(EgmcNative.nativeReadResource(handle, uri))
            ?: throw EgmcException("resources/read 返回空结果", code = "parse", phase = "resources/read")
        return EgmcResourceContent(contents = data.objectList("contents"), raw = data)
    }

    /** `resources/templates/list`（自动翻页）。阻塞调用，禁止主线程调用。 */
    fun listResourceTemplates(): List<EgmcResourceTemplate> {
        checkOpen("resources/templates/list")
        return unwrapArray(EgmcNative.nativeListResourceTemplates(handle)).let { arr ->
            (0 until arr.length()).mapNotNull { i ->
                arr.optJSONObject(i)?.let(EgmcResourceTemplate::fromJson)
            }
        }
    }

    /** `prompts/list`（自动翻页）。阻塞调用，禁止主线程调用。 */
    fun listPrompts(): List<EgmcPrompt> {
        checkOpen("prompts/list")
        return unwrapArray(EgmcNative.nativeListPrompts(handle)).let { arr ->
            (0 until arr.length()).mapNotNull { i -> arr.optJSONObject(i)?.let(EgmcPrompt::fromJson) }
        }
    }

    /** `prompts/get`。阻塞调用，禁止主线程调用。 */
    fun getPrompt(name: String, arguments: JSONObject? = null): EgmcPromptResult {
        checkOpen("prompts/get")
        val data = unwrapObject(EgmcNative.nativeGetPrompt(handle, name, arguments?.toString()))
            ?: throw EgmcException("prompts/get 返回空结果", code = "parse", phase = "prompts/get")
        return EgmcPromptResult.fromJson(data)
    }

    /** `completion/complete`（仅当服务器声明 completions 能力）。阻塞调用，禁止主线程调用。 */
    fun complete(ref: JSONObject, argumentName: String, argumentValue: String): JSONObject {
        checkOpen("completion/complete")
        val argument = JSONObject().put("name", argumentName).put("value", argumentValue)
        val params = JSONObject().put("ref", ref).put("argument", argument)
        val result = callRaw("completion/complete", params)
        return result as? JSONObject
            ?: throw EgmcException(
                "completion/complete 结果不是 JSON 对象",
                code = "parse",
                phase = "completion/complete",
            )
    }

    /** `ping`。阻塞调用，禁止主线程调用。 */
    fun ping() {
        checkOpen("ping")
        parseEnvelope(EgmcNative.nativePing(handle))
    }

    /**
     * 原始 JSON-RPC 调用：返回原生 `result`（JSONObject / JSONArray / 基础类型 / null）。
     * 用于访问 SDK 未封装的方法或扩展字段。阻塞调用，禁止主线程调用。
     */
    fun callRaw(method: String, params: JSONObject? = null): Any? {
        checkOpen("call_raw")
        val env = parseEnvelope(EgmcNative.nativeCallRaw(handle, method, params?.toString()))
        if (!env.has("data") || env.isNull("data")) return null
        return env.opt("data")
    }

    private fun checkOpen(phase: String) {
        if (closed) throw EgmcException("客户端已关闭，不能再调用", code = "closed", phase = phase)
    }

    /** 客户端构造器（只做配置收集，不发起网络请求）。 */
    class Builder {
        var url: String = ""
        var bearerToken: String? = null
        var headers: MutableMap<String, String> = mutableMapOf()
        var timeoutMs: Long = 30_000
        var maxResponseBytes: Int = 4 * 1024 * 1024

        /**
         * 校验配置并创建原生客户端句柄（不连接）。
         * 配置非法（url / token / 请求头 / 超时 / 上限）抛 [EgmcException]（code=config）。
         */
        fun build(): EgmcClient {
            val cfg = JSONObject()
            cfg.put("url", url)
            bearerToken?.let { cfg.put("bearerToken", it) }
            if (headers.isNotEmpty()) {
                val h = JSONObject()
                for ((k, v) in headers) h.put(k, v)
                cfg.put("headers", h)
            }
            cfg.put("timeoutMs", timeoutMs)
            cfg.put("maxResponseBytes", maxResponseBytes)
            val env = parseEnvelope(EgmcNative.nativeNew(cfg.toString()))
            val handle = env.optJSONObject("data")?.optLong("handle", 0L) ?: 0L
            if (handle <= 0L) {
                throw EgmcException("nativeNew 未返回有效句柄", code = "internal")
            }
            return EgmcClient(handle)
        }
    }
}

private fun parseEnvelope(envelope: String?): JSONObject {
    if (envelope == null) throw EgmcException("native 返回空信封", code = "internal")
    val obj = try {
        JSONObject(envelope)
    } catch (e: Exception) {
        throw EgmcException("native 返回非法信封: ${e.message}", code = "internal", cause = e)
    }
    if (!obj.optBoolean("ok", false)) {
        val err = obj.optJSONObject("error")
        val code = err?.nullableString("code")
        val message = err?.optString("message")?.takeIf { it.isNotEmpty() } ?: "EGMC 调用失败"
        val httpStatus = err?.nullableInt("httpStatus")
        val rpcCode = err?.nullableInt("rpcCode")
        val phase = err?.nullableString("phase")
        throw EgmcException(
            message = message,
            code = code,
            httpStatus = httpStatus,
            rpcCode = rpcCode,
            phase = phase,
        )
    }
    return obj
}

private fun parseEnvelopeOrNull(envelope: String?): JSONObject? {
    if (envelope == null) return null
    val obj = try {
        JSONObject(envelope)
    } catch (_: Exception) {
        return null
    }
    return if (obj.optBoolean("ok", false)) obj else null
}

private fun optionalObjectData(envelope: String?): JSONObject? {
    val env = parseEnvelopeOrNull(envelope) ?: return null
    if (!env.has("data") || env.isNull("data")) return null
    return env.optJSONObject("data")
}

private fun unwrapArray(envelope: String?): JSONArray {
    val env = parseEnvelope(envelope)
    if (!env.has("data") || env.isNull("data")) return JSONArray()
    return env.optJSONArray("data")
        ?: throw EgmcException("native 返回 data 不是 JSON 数组", code = "internal")
}

private fun unwrapObject(envelope: String?): JSONObject? {
    val env = parseEnvelope(envelope)
    if (!env.has("data") || env.isNull("data")) return null
    return env.optJSONObject("data")
        ?: throw EgmcException("native 返回 data 不是 JSON 对象", code = "internal")
}