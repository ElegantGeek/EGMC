package com.elegantgeek.egmc

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.nio.charset.StandardCharsets
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/**
 * JVM 宿主冒烟测试（不依赖 Android 设备）。
 *
 * 加载 host 编译的 `libegmc_jni.so`，经真实 Kotlin [EgmcClient] 连接测试内置的 Raw HTTP MCP
 * Streamable HTTP 服务端，走通 initialize → notifications/initialized → tools/list（含 SSE 响应
 * 与分页）→ tools/call（成功 / 工具 isError / JSON-RPC error）→ resources / prompts / completion /
 * ping / callRaw → close。同时验证 401 映射、关闭后调用报错与请求头契约。
 *
 * 运行：`./gradlew :egmc:testDebugUnitTest --tests com.elegantgeek.egmc.JvmSmokeTest`
 */
class JvmSmokeTest {

    private data class HttpRequest(
        val method: String,
        val headers: Map<String, String>,
        val body: ByteArray,
    )

    private data class HttpResponse(
        val status: Int,
        val contentType: String?,
        val body: ByteArray,
        val extraHeaders: Map<String, String> = emptyMap(),
    )

    private class MockMcpServer(private val token: String) {
        private val serverSocket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
        private val executor = Executors.newCachedThreadPool()
        @Volatile
        private var running = true

        val requests: MutableList<Pair<Map<String, String>, JSONObject>> =
            Collections.synchronizedList(mutableListOf())
        val sseMode = AtomicBoolean(false)
        val forcedStatus = AtomicReference<Int?>(null)
        val slowMethod = AtomicReference<String?>(null)
        val slowDelayMs = AtomicInteger(0)
        val slowStarted = CountDownLatch(1)
        val deleteCount = AtomicInteger(0)
        @Volatile
        private var sessionId: String? = null

        val url: String get() = "http://127.0.0.1:${serverSocket.localPort}/mcp"

        init {
            executor.execute {
                while (running) {
                    val socket = try {
                        serverSocket.accept()
                    } catch (e: Exception) {
                        break
                    }
                    executor.execute { socket.use { handleSocket(it) } }
                }
            }
        }

        fun stop() {
            running = false
            runCatching { serverSocket.close() }
            executor.shutdownNow()
        }

        private fun readRequest(input: InputStream): HttpRequest? {
            val headerText = StringBuilder()
            while (!headerText.endsWith("\r\n\r\n")) {
                val b = input.read()
                if (b < 0) return null
                headerText.append(b.toChar())
            }
            val lines = headerText.toString().split("\r\n")
            val requestLine = lines[0].split(" ")
            val method = requestLine.getOrElse(0) { "" }
            val headers = HashMap<String, String>()
            for (i in 1 until lines.size) {
                val idx = lines[i].indexOf(':')
                if (idx > 0) {
                    headers[lines[i].substring(0, idx).trim().lowercase()] =
                        lines[i].substring(idx + 1).trim()
                }
            }
            val len = headers["content-length"]?.toIntOrNull() ?: 0
            val body = if (len > 0) input.readNBytes(len) else ByteArray(0)
            return HttpRequest(method, headers, body)
        }

        private fun writeResponse(out: OutputStream, response: HttpResponse) {
            val reason = when (response.status) {
                200 -> "OK"
                202 -> "Accepted"
                400 -> "Bad Request"
                401 -> "Unauthorized"
                406 -> "Not Acceptable"
                415 -> "Unsupported Media Type"
                500 -> "Internal Server Error"
                else -> "Status"
            }
            val sb = StringBuilder("HTTP/1.1 ${response.status} $reason\r\n")
            sb.append("Connection: close\r\n")
            sb.append("Content-Length: ${response.body.size}\r\n")
            response.contentType?.let { sb.append("Content-Type: $it\r\n") }
            for ((k, v) in response.extraHeaders) sb.append("$k: $v\r\n")
            sb.append("\r\n")
            out.write(sb.toString().toByteArray(StandardCharsets.ISO_8859_1))
            out.write(response.body)
            out.flush()
        }

        private fun jsonResponse(
            status: Int,
            obj: JSONObject,
            extra: Map<String, String> = emptyMap(),
        ): HttpResponse = HttpResponse(
            status = status,
            contentType = "application/json",
            body = obj.toString().toByteArray(StandardCharsets.UTF_8),
            extraHeaders = extra,
        )

        private fun handleSocket(socket: Socket) {
            try {
                val input = socket.getInputStream()
                val out = socket.getOutputStream()
                val req = readRequest(input) ?: return
                val response = dispatch(req)
                writeResponse(out, response)
            } catch (e: Exception) {
                e.printStackTrace()
            }
        }

        private fun dispatch(req: HttpRequest): HttpResponse {
            if (req.method == "DELETE") {
                deleteCount.incrementAndGet()
                return HttpResponse(200, null, ByteArray(0))
            }
            val body = JSONObject(String(req.body, StandardCharsets.UTF_8))
            val headers = req.headers
            requests.add(headers to body)

            forcedStatus.get()?.let { status ->
                return jsonResponse(status, JSONObject().put("error", "forced"))
            }
            if (headers["authorization"] != "Bearer $token") {
                return jsonResponse(401, JSONObject().put("error", "unauthorized"))
            }
            if (headers["content-type"] != "application/json") {
                return jsonResponse(415, JSONObject().put("error", "content-type"))
            }
            val accept = headers["accept"] ?: ""
            if (!accept.contains("application/json") || !accept.contains("text/event-stream")) {
                return jsonResponse(406, JSONObject().put("error", "accept"))
            }

            val method = body.optString("method")
            val id = body.opt("id")
            val params = body.optJSONObject("params") ?: JSONObject()
            if (method == slowMethod.get()) {
                slowStarted.countDown()
                Thread.sleep(slowDelayMs.get().toLong())
            }

            if (method == "initialize") {
                sessionId = "jvm-sess-1"
                val result = JSONObject()
                    .put("protocolVersion", "2025-06-18")
                    .put(
                        "capabilities",
                        JSONObject()
                            .put("tools", JSONObject())
                            .put("resources", JSONObject())
                            .put("prompts", JSONObject())
                            .put("completions", JSONObject()),
                    )
                    .put(
                        "serverInfo",
                        JSONObject().put("name", "jvm-mock").put("version", "0.1.0").put("title", "JVM Mock"),
                    )
                    .put("instructions", "jvm smoke instructions")
                return jsonResponse(
                    200,
                    JSONObject().put("jsonrpc", "2.0").put("id", id).put("result", result),
                    mapOf("Mcp-Session-Id" to "jvm-sess-1"),
                )
            }
            if (headers["mcp-session-id"] != sessionId) {
                return jsonResponse(400, JSONObject().put("error", "missing Mcp-Session-Id"))
            }
            if (headers["mcp-protocol-version"] != "2025-06-18") {
                return jsonResponse(400, JSONObject().put("error", "missing MCP-Protocol-Version"))
            }
            if (method == "notifications/initialized") {
                return HttpResponse(202, null, ByteArray(0))
            }

            val response = JSONObject().put("jsonrpc", "2.0").put("id", id)
            when (method) {
                "tools/list" -> {
                    if (params.optString("cursor") == "page2") {
                        response.put(
                            "result",
                            JSONObject().put(
                                "tools",
                                JSONArray().put(
                                    JSONObject()
                                        .put("name", "smoke_beta")
                                        .put("description", "second")
                                        .put("inputSchema", JSONObject().put("type", "object")),
                                ),
                            ),
                        )
                    } else {
                        response.put(
                            "result",
                            JSONObject()
                                .put("nextCursor", "page2")
                                .put(
                                    "tools",
                                    JSONArray().put(
                                        JSONObject()
                                            .put("name", "smoke_echo")
                                            .put("title", "回显")
                                            .put("description", "原样返回文本")
                                            .put(
                                                "inputSchema",
                                                JSONObject()
                                                    .put("type", "object")
                                                    .put(
                                                        "properties",
                                                        JSONObject().put("text", JSONObject().put("type", "string")),
                                                    ),
                                            ),
                                    ),
                                ),
                        )
                    }
                }
                "tools/call" -> {
                    val name = params.optString("name")
                    val args = params.optJSONObject("arguments") ?: JSONObject()
                    when (name) {
                        "smoke_echo" -> response.put(
                            "result",
                            JSONObject()
                                .put(
                                    "content",
                                    JSONArray().put(
                                        JSONObject().put("type", "text").put("text", "echo:ok"),
                                    ),
                                )
                                .put("structuredContent", JSONObject().put("echo", args.optString("text")))
                                .put("isError", false),
                        )
                        "smoke_fail" -> response.put(
                            "result",
                            JSONObject()
                                .put(
                                    "content",
                                    JSONArray().put(
                                        JSONObject().put("type", "text").put("text", "smoke-boom"),
                                    ),
                                )
                                .put("isError", true),
                        )
                        "rpc_error" -> response.put(
                            "error",
                            JSONObject()
                                .put("code", -32602)
                                .put("message", "bad params")
                                .put("data", JSONObject().put("field", "x")),
                        )
                        else -> response.put(
                            "result",
                            JSONObject()
                                .put(
                                    "content",
                                    JSONArray().put(
                                        JSONObject().put("type", "text").put("text", "tool_not_found: $name"),
                                    ),
                                )
                                .put("isError", true),
                        )
                    }
                }
                "resources/list" -> response.put(
                    "result",
                    JSONObject().put(
                        "resources",
                        JSONArray().put(
                            JSONObject()
                                .put("uri", "mem://a")
                                .put("name", "A")
                                .put("mimeType", "text/plain"),
                        ),
                    ),
                )
                "resources/read" -> response.put(
                    "result",
                    JSONObject().put(
                        "contents",
                        JSONArray().put(
                            JSONObject().put("uri", params.optString("uri")).put("text", "hello"),
                        ),
                    ),
                )
                "resources/templates/list" -> response.put(
                    "result",
                    JSONObject().put(
                        "resourceTemplates",
                        JSONArray().put(JSONObject().put("uriTemplate", "mem://{id}").put("name", "T")),
                    ),
                )
                "prompts/list" -> response.put(
                    "result",
                    JSONObject().put(
                        "prompts",
                        JSONArray().put(
                            JSONObject()
                                .put("name", "greet")
                                .put("description", "d")
                                .put("arguments", JSONArray().put(JSONObject().put("name", "who"))),
                        ),
                    ),
                )
                "prompts/get" -> response.put(
                    "result",
                    JSONObject()
                        .put("description", "d")
                        .put(
                            "messages",
                            JSONArray().put(
                                JSONObject()
                                    .put("role", "user")
                                    .put("content", JSONObject().put("type", "text").put("text", "hi")),
                            ),
                        ),
                )
                "completion/complete" -> {
                    if (params.optJSONObject("argument")?.optString("value") == "boom") {
                        response.put(
                            "error",
                            JSONObject().put("code", -32602).put("message", "bad completion"),
                        )
                    } else {
                        response.put(
                            "result",
                            JSONObject().put(
                                "completion",
                                JSONObject().put("values", JSONArray().put("a")).put("total", 2),
                            ),
                        )
                    }
                }
                "ping" -> response.put("result", JSONObject())
                else -> response.put(
                    "error",
                    JSONObject().put("code", -32601).put("message", "method not found: $method"),
                )
            }

            if (sseMode.get()) {
                val payload = buildString {
                    append("event: message\n")
                    append("data:\n\n")
                    append("event: message\n")
                    append("data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/message\",\"params\":{}}\n\n")
                    append("event: message\n")
                    append("data: ")
                    append(response)
                    append("\n\n")
                }.toByteArray(StandardCharsets.UTF_8)
                return HttpResponse(200, "text/event-stream", payload)
            }
            return jsonResponse(200, response)
        }
    }

    @Test
    fun jvmSmoke() {
        val server = MockMcpServer("dev-token")
        try {
            val builder = EgmcClient.Builder().apply {
                url = server.url
                bearerToken = "dev-token"
                headers["X-Test"] = "1"
                timeoutMs = 5000
            }
            val client = builder.build()
            try {
                check(!client.isConnected) { "build 后不应自动连接" }
                client.connect()
                check(client.isConnected) { "connect 后应已连接" }
                check(client.sessionId == "jvm-sess-1") { "应保存 Mcp-Session-Id，实际 ${client.sessionId}" }

                val info = client.serverInfo ?: error("serverInfo 为空")
                check(info.name == "jvm-mock" && info.version == "0.1.0" && info.title == "JVM Mock")
                check(info.protocolVersion == "2025-06-18")
                check(info.instructions == "jvm smoke instructions")
                val caps = client.capabilities ?: error("capabilities 为空")
                check(caps.tools && caps.resources && caps.prompts && caps.completions && !caps.logging)

                client.connect() // 幂等

                val tools = client.listTools()
                check(tools.size == 2) { "应翻页合并两页工具，实际 ${tools.size}" }
                check(tools[0].name == "smoke_echo" && tools[0].title == "回显")
                check(tools[0].inputSchema?.optJSONObject("properties")?.has("text") == true)
                check(tools[1].name == "smoke_beta")

                server.sseMode.set(true)
                val sseTools = client.listTools()
                check(sseTools.size == 2) { "SSE 响应应可解析并翻页" }
                server.sseMode.set(false)

                val res = client.callTool("smoke_echo", JSONObject().put("text", "hi"))
                check(!res.isError)
                check(res.structuredContent?.optString("echo") == "hi")
                check(res.content[0].optString("text") == "echo:ok")

                val failed = client.callTool("smoke_fail")
                check(failed.isError) { "工具 isError 应原样返回" }
                check(failed.content[0].optString("text") == "smoke-boom")

                val unknown = client.callTool("nope")
                check(unknown.isError && unknown.content[0].optString("text") == "tool_not_found: nope")

                val rpcErr = runCatching { client.callTool("rpc_error") }.exceptionOrNull()
                check(rpcErr is EgmcException) { "JSON-RPC error 应抛 EgmcException，实际 $rpcErr" }
                check(rpcErr.code == "protocol" && rpcErr.rpcCode == -32602 && rpcErr.phase == "tools/call")
                check(rpcErr.message == "bad params")

                val resources = client.listResources()
                check(resources.size == 1 && resources[0].uri == "mem://a" && resources[0].mimeType == "text/plain")
                val read = client.readResource("mem://a")
                check(read.contents[0].optString("text") == "hello")
                val templates = client.listResourceTemplates()
                check(templates.size == 1 && templates[0].uriTemplate == "mem://{id}")
                val prompts = client.listPrompts()
                check(prompts.size == 1 && prompts[0].name == "greet")
                val got = client.getPrompt("greet", JSONObject().put("who", "x"))
                check(got.description == "d" && got.messages.isNotEmpty())
                val completion = client.complete(
                    JSONObject().put("type", "ref/prompt").put("name", "greet"),
                    "who",
                    "w",
                )
                check(completion.optJSONObject("completion")?.optInt("total") == 2)
                val invArg = runCatching {
                    client.complete(
                        JSONObject().put("type", "ref/prompt").put("name", "greet"),
                        " ",
                        "x",
                    )
                }.exceptionOrNull()
                check(
                    invArg is EgmcException &&
                        invArg.code == "invalid_argument" &&
                        invArg.phase == "completion/complete",
                ) { "空 argument name 应报 invalid_argument@completion/complete，实际 $invArg" }
                val compErr = runCatching {
                    client.complete(
                        JSONObject().put("type", "ref/prompt").put("name", "greet"),
                        "who",
                        "boom",
                    )
                }.exceptionOrNull()
                check(
                    compErr is EgmcException &&
                        compErr.code == "protocol" &&
                        compErr.rpcCode == -32602 &&
                        compErr.phase == "completion/complete",
                ) { "completion 错误应映射 phase=completion/complete，实际 $compErr" }
                client.ping()
                val raw = client.callRaw("ping")

                // 进行中的网络调用不应阻塞只读属性（UI 查询不会 ANR）
                server.slowMethod.set("resources/list")
                server.slowDelayMs.set(1500)
                val bgError = AtomicReference<Throwable?>(null)
                val bg = Thread {
                    try {
                        client.listResources()
                    } catch (t: Throwable) {
                        bgError.set(t)
                    }
                }
                bg.start()
                check(server.slowStarted.await(2, TimeUnit.SECONDS)) { "慢请求未开始" }
                val t0 = System.nanoTime()
                val sidDuring = client.sessionId
                val connectedDuring = client.isConnected
                val infoDuring = client.serverInfo
                val elapsedMs = (System.nanoTime() - t0) / 1_000_000
                check(sidDuring == "jvm-sess-1" && connectedDuring && infoDuring?.name == "jvm-mock") {
                    "慢请求期间 getter 结果异常: sid=$sidDuring connected=$connectedDuring info=$infoDuring"
                }
                check(elapsedMs < 700) { "getter 被进行中的网络调用阻塞了 ${elapsedMs}ms" }
                bg.join(4000)
                check(!bg.isAlive) { "慢请求未在预期时间内完成" }
                check(bgError.get() == null) { "慢请求失败: ${bgError.get()}" }
                server.slowMethod.set(null)
                check(raw is JSONObject) { "callRaw 应返回原始 JSON result，实际 $raw" }

                // 401 映射
                val bad = EgmcClient.Builder().apply {
                    url = server.url
                    bearerToken = "wrong"
                }.build()
                val badErr = runCatching { bad.connect() }.exceptionOrNull()
                check(badErr is EgmcException && badErr.code == "http" && badErr.httpStatus == 401) {
                    "错误 token 应映射 http/401，实际 $badErr"
                }
                check(!bad.isConnected)
                bad.close()

                // 请求头契约
                val reqs = server.requests.toList()
                check(reqs.isNotEmpty())
                val authorizedReqs = reqs.filter { it.first["authorization"] == "Bearer dev-token" }
                check(authorizedReqs.isNotEmpty())
                check(authorizedReqs.all { it.first["x-test"] == "1" }) { "正常请求都应带自定义请求头 X-Test" }
                check(
                    authorizedReqs.any {
                        it.first["mcp-session-id"] == "jvm-sess-1" &&
                            it.first["mcp-protocol-version"] == "2025-06-18"
                    },
                ) { "后续请求应携带 Mcp-Session-Id 与 MCP-Protocol-Version" }

                client.close()
                check(!client.isConnected)
                check(client.serverInfo == null && client.capabilities == null && client.sessionId == null)
                val closedErr = runCatching { client.ping() }.exceptionOrNull()
                check(closedErr is EgmcException && closedErr.code == "closed") { "关闭后调用应报 closed，实际 $closedErr" }
                client.close() // 幂等
                check(server.deleteCount.get() == 1) { "已连接客户端 close 应向服务器发送一次 DELETE 终止会话，实际 ${server.deleteCount.get()}" }
                println("[smoke] PASS")
            } finally {
                runCatching { client.close() }
            }
        } finally {
            server.stop()
        }
    }
}