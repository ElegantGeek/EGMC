package com.elegantgeek.egmc

/**
 * EGMC SDK 统一异常：连接、配置、HTTP、超时、协议、解析与 JNI 错误都包装成该类型。
 *
 * @property code 稳定错误类别：config / invalid_argument / not_connected / closed / http /
 *                protocol / timeout / transport / parse / response_too_large / unsupported / internal
 * @property httpStatus HTTP 响应码（仅 http 错误）
 * @property rpcCode JSON-RPC error.code（仅 protocol 错误）
 * @property phase 失败阶段：config / initialize / initialized / tools/list / tools/call /
 *                resources/list / resources/read / resources/templates/list / prompts/list / prompts/get /
 *                completion/complete / ping / call_raw / close
 */
class EgmcException(
    message: String,
    val code: String? = null,
    val httpStatus: Int? = null,
    val rpcCode: Int? = null,
    val phase: String? = null,
    cause: Throwable? = null,
) : Exception(message, cause) {
    override fun toString(): String {
        val parts = buildList {
            code?.let { add("code=$it") }
            httpStatus?.let { add("httpStatus=$it") }
            rpcCode?.let { add("rpcCode=$it") }
            phase?.let { add("phase=$it") }
        }
        return if (parts.isEmpty()) "EgmcException: ${message}" else "EgmcException(${parts.joinToString(", ")}): $message"
    }
}