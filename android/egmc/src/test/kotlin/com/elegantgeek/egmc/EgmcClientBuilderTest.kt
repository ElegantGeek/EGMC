package com.elegantgeek.egmc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class EgmcClientBuilderTest {

    private fun builder(): EgmcClient.Builder = EgmcClient.Builder().apply {
        url = "http://127.0.0.1:1/mcp"
    }

    @Test
    fun validBuilderCreatesClientWithoutConnecting() {
        val client = builder().apply {
            bearerToken = "tok"
            headers["X-Test"] = "1"
            timeoutMs = 5000
            maxResponseBytes = 8192
        }.build()
        try {
            assertFalse(client.isConnected)
            assertEquals(null, client.serverInfo)
            assertEquals(null, client.capabilities)
            assertEquals(null, client.sessionId)
        } finally {
            client.close()
        }
    }

    @Test
    fun invalidConfigIsRejectedWithConfigCode() {
        val cases = listOf<EgmcClient.Builder.() -> Unit>(
            { url = "ftp://127.0.0.1/mcp" },
            { url = "http://0.0.0.0:8080/mcp" },
            { url = "http://a b/mcp" },
            { url = "" },
            { bearerToken = "" },
            { bearerToken = "bad token" },
            { bearerToken = "令牌" },
            { headers["Authorization"] = "Bearer x" },
            { headers["Bad Name"] = "v" },
            { headers["X-A"] = "line1\r\nline2" },
            { timeoutMs = 0 },
            { maxResponseBytes = 0 },
        )
        for (mutate in cases) {
            val b = builder()
            b.mutate()
            val err = runCatching { b.build() }.exceptionOrNull()
            check(err is EgmcException) { "期望 EgmcException，实际 $err" }
            assertEquals("config", err.code)
        }
    }

    @Test
    fun closeWithoutConnectIsSafeAndIdempotent() {
        val client = builder().build()
        client.close()
        client.close()
        assertFalse(client.isConnected)
        val err = runCatching { client.ping() }.exceptionOrNull()
        check(err is EgmcException && err.code == "closed")
    }
}