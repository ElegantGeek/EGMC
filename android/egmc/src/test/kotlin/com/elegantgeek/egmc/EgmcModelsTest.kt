package com.elegantgeek.egmc

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EgmcModelsTest {

    @Test
    fun toolParsesNullableOptionalFields() {
        val raw = JSONObject(
            """
            {"name":"alpha","title":"Alpha","description":"first",
             "inputSchema":{"type":"object","properties":{"text":{"type":"string"}}},
             "annotations":{"readOnlyHint":true}}
            """.trimIndent()
        )
        val tool = EgmcTool.fromJson(raw)
        assertEquals("alpha", tool.name)
        assertEquals("Alpha", tool.title)
        assertEquals("first", tool.description)
        assertEquals("object", tool.inputSchema?.optString("type"))
        assertNull(tool.outputSchema)
        assertTrue(tool.annotations?.optBoolean("readOnlyHint") == true)
        assertTrue(tool.raw === raw)

        val bare = EgmcTool.fromJson(JSONObject("""{"name":"bare"}"""))
        assertNull(bare.title)
        assertNull(bare.description)
        assertNull(bare.inputSchema)
        assertNull(bare.annotations)
    }

    @Test
    fun toolResultPreservesIsErrorStructuredContentAndRaw() {
        val raw = JSONObject(
            """{"content":[{"type":"text","text":"echo:ok"}],"structuredContent":{"echo":"hi"},"isError":false,"extraField":1}"""
        )
        val result = EgmcToolResult.fromJson(raw)
        assertFalse(result.isError)
        assertEquals("echo:ok", result.content[0].optString("text"))
        assertEquals("hi", result.structuredContent?.optString("echo"))
        assertEquals(1, result.raw.optInt("extraField"))

        val failed = EgmcToolResult.fromJson(JSONObject("""{"content":[{"type":"text","text":"boom"}],"isError":true}"""))
        assertTrue(failed.isError)
        assertNull(failed.structuredContent)
    }

    @Test
    fun capabilitiesReflectDeclaredSections() {
        val caps = EgmcCapabilities(JSONObject("""{"tools":{},"resources":{},"prompts":{}}"""))
        assertTrue(caps.tools)
        assertTrue(caps.resources)
        assertTrue(caps.prompts)
        assertFalse(caps.completions)
        assertFalse(caps.logging)
        val empty = EgmcCapabilities(JSONObject("{}"))
        assertFalse(empty.tools || empty.resources || empty.prompts)
    }

    @Test
    fun serverInfoParsesEnvelopeData() {
        val data = JSONObject(
            """{"name":"mock","version":"1.2.3","title":"Mock","protocolVersion":"2025-06-18",
                "instructions":"hello","raw":{"name":"mock","version":"1.2.3"}}"""
        )
        val info = EgmcServerInfo.fromEnvelopeData(data)
        assertEquals("mock", info.name)
        assertEquals("1.2.3", info.version)
        assertEquals("Mock", info.title)
        assertEquals("2025-06-18", info.protocolVersion)
        assertEquals("hello", info.instructions)
        assertEquals("mock", info.raw.optString("name"))
    }

    @Test
    fun resourceTemplatePromptAndContentParsing() {
        val res = EgmcResource.fromJson(JSONObject("""{"uri":"mem://a","name":"A","mimeType":"text/plain"}"""))
        assertEquals("mem://a", res.uri)
        assertEquals("text/plain", res.mimeType)
        assertNull(res.description)

        val tpl = EgmcResourceTemplate.fromJson(JSONObject("""{"uriTemplate":"mem://{id}","name":"T"}"""))
        assertEquals("mem://{id}", tpl.uriTemplate)
        assertNull(tpl.title)

        val prompt = EgmcPrompt.fromJson(JSONObject("""{"name":"greet","arguments":[{"name":"who"}]}"""))
        assertEquals("greet", prompt.name)
        assertEquals("who", prompt.arguments[0].optString("name"))

        val content = EgmcResourceContent(
            contents = listOf(JSONObject("""{"uri":"mem://a","text":"hello"}""")),
            raw = JSONObject("""{"contents":[]}"""),
        )
        assertEquals("hello", content.contents[0].optString("text"))
    }

    @Test
    fun exceptionCarriesStructuredFields() {
        val e = EgmcException("boom", code = "protocol", httpStatus = null, rpcCode = -32602, phase = "tools/call")
        assertEquals("protocol", e.code)
        assertEquals(-32602, e.rpcCode)
        assertEquals("tools/call", e.phase)
        assertTrue(e.toString().contains("code=protocol"))
        assertTrue(e.toString().contains("rpcCode=-32602"))
        assertNull(e.httpStatus)
    }
}