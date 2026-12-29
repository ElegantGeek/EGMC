package com.elegantgeek.egmc

import org.json.JSONObject

internal fun JSONObject.nullableString(key: String): String? {
    if (!has(key) || isNull(key)) return null
    return optString(key)
}

internal fun JSONObject.nullableObject(key: String): JSONObject? {
    if (!has(key) || isNull(key)) return null
    return optJSONObject(key)
}

internal fun JSONObject.nullableInt(key: String): Int? {
    if (!has(key) || isNull(key)) return null
    return optInt(key)
}

internal fun JSONObject.objectList(key: String): List<JSONObject> {
    val arr = optJSONArray(key) ?: return emptyList()
    val out = ArrayList<JSONObject>(arr.length())
    for (i in 0 until arr.length()) {
        val o = arr.optJSONObject(i)
        if (o != null) out.add(o)
    }
    return out
}

/** `initialize` 返回的 serverInfo + 协商后的协议版本 / instructions。 */
data class EgmcServerInfo(
    val name: String,
    val version: String,
    val title: String?,
    val protocolVersion: String?,
    val instructions: String?,
    val raw: JSONObject,
) {
    internal companion object {
        fun fromEnvelopeData(data: JSONObject): EgmcServerInfo = EgmcServerInfo(
            name = data.optString("name"),
            version = data.optString("version"),
            title = data.nullableString("title"),
            protocolVersion = data.nullableString("protocolVersion"),
            instructions = data.nullableString("instructions"),
            raw = data.optJSONObject("raw") ?: JSONObject(),
        )
    }
}

/** `initialize` 返回的 capabilities（保留 raw JSON）。 */
data class EgmcCapabilities(val raw: JSONObject) {
    private fun has(key: String): Boolean = raw.has(key) && !raw.isNull(key)
    val tools: Boolean get() = has("tools")
    val resources: Boolean get() = has("resources")
    val prompts: Boolean get() = has("prompts")
    val logging: Boolean get() = has("logging")
    val completions: Boolean get() = has("completions")
}

/** `tools/list` 中的一个工具描述。 */
data class EgmcTool(
    val name: String,
    val title: String?,
    val description: String?,
    val inputSchema: JSONObject?,
    val outputSchema: JSONObject?,
    val annotations: JSONObject?,
    val raw: JSONObject,
) {
    internal companion object {
        fun fromJson(raw: JSONObject): EgmcTool = EgmcTool(
            name = raw.optString("name"),
            title = raw.nullableString("title"),
            description = raw.nullableString("description"),
            inputSchema = raw.nullableObject("inputSchema"),
            outputSchema = raw.nullableObject("outputSchema"),
            annotations = raw.nullableObject("annotations"),
            raw = raw,
        )
    }
}

/** `tools/call` 的原生结果。`isError=true` 表示工具业务错误，不是协议错误。 */
data class EgmcToolResult(
    val content: List<JSONObject>,
    val structuredContent: JSONObject?,
    val isError: Boolean,
    val raw: JSONObject,
) {
    internal companion object {
        fun fromJson(raw: JSONObject): EgmcToolResult = EgmcToolResult(
            content = raw.objectList("content"),
            structuredContent = raw.nullableObject("structuredContent"),
            isError = raw.optBoolean("isError", false),
            raw = raw,
        )
    }
}

/** `resources/list` 中的一个资源。 */
data class EgmcResource(
    val uri: String,
    val name: String,
    val title: String?,
    val description: String?,
    val mimeType: String?,
    val raw: JSONObject,
) {
    internal companion object {
        fun fromJson(raw: JSONObject): EgmcResource = EgmcResource(
            uri = raw.optString("uri"),
            name = raw.optString("name"),
            title = raw.nullableString("title"),
            description = raw.nullableString("description"),
            mimeType = raw.nullableString("mimeType"),
            raw = raw,
        )
    }
}

/** `resources/templates/list` 中的一个资源模板。 */
data class EgmcResourceTemplate(
    val uriTemplate: String,
    val name: String,
    val title: String?,
    val description: String?,
    val mimeType: String?,
    val raw: JSONObject,
) {
    internal companion object {
        fun fromJson(raw: JSONObject): EgmcResourceTemplate = EgmcResourceTemplate(
            uriTemplate = raw.optString("uriTemplate"),
            name = raw.optString("name"),
            title = raw.nullableString("title"),
            description = raw.nullableString("description"),
            mimeType = raw.nullableString("mimeType"),
            raw = raw,
        )
    }
}

/** `resources/read` 结果（contents 数组 + raw）。 */
data class EgmcResourceContent(
    val contents: List<JSONObject>,
    val raw: JSONObject,
)

/** `prompts/list` 中的一个提示模板。 */
data class EgmcPrompt(
    val name: String,
    val title: String?,
    val description: String?,
    val arguments: List<JSONObject>,
    val raw: JSONObject,
) {
    internal companion object {
        fun fromJson(raw: JSONObject): EgmcPrompt = EgmcPrompt(
            name = raw.optString("name"),
            title = raw.nullableString("title"),
            description = raw.nullableString("description"),
            arguments = raw.objectList("arguments"),
            raw = raw,
        )
    }
}

/** `prompts/get` 结果。 */
data class EgmcPromptResult(
    val description: String?,
    val messages: List<JSONObject>,
    val raw: JSONObject,
) {
    internal companion object {
        fun fromJson(raw: JSONObject): EgmcPromptResult = EgmcPromptResult(
            description = raw.nullableString("description"),
            messages = raw.objectList("messages"),
            raw = raw,
        )
    }
}