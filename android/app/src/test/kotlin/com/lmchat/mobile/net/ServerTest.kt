package com.lmchat.mobile.net

import com.lmchat.mobile.data.Connection
import com.lmchat.mobile.data.Problem
import java.io.IOException
import java.net.ServerSocket
import kotlin.concurrent.thread
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.SocketPolicy
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class ServerTest {
    private val web = MockWebServer().apply { start() }
    private val to = Connection("http://localhost:${web.port}", "sk-test")
    private val server = Server()

    @After
    fun close() = web.shutdown()

    private fun answer(body: String, code: Int = 200) = web.enqueue(MockResponse().setResponseCode(code).setBody(body))
    private fun delta(field: String, text: String) = "data: " + JSONObject("""{"choices":[{"delta":{}}]}""").apply {
        getJSONArray("choices").getJSONObject(0).getJSONObject("delta").put(field, text)
    } + "\n\n"

    private fun problem(work: suspend () -> Unit): String = runBlocking {
        try {
            work()
            fail("there should be an error")
            ""
        } catch (e: Problem) {
            e.message.orEmpty()
        }
    }

    @Test
    fun modelsOfLmStudio() = runBlocking {
        answer("""{"data":[{"id":"loaded"},{"id":"asleep"},{"id":"search"},{"id":"other","context_length":1000}]}""")
        answer(
            """{"data":[{"id":"loaded","type":"vlm","state":"loaded","max_context_length":262144,"loaded_context_length":4096},
               {"id":"asleep","type":"llm","state":"not-loaded","max_context_length":262144},
               {"id":"search","type":"embeddings","state":"loaded","max_context_length":2048}]}""",
        )
        assertEquals(listOf(ModelInfo("loaded", 4096, true), ModelInfo("asleep", 32_768, false), ModelInfo("other", 1000, null)), server.models(to))
        val first = web.takeRequest()
        assertEquals("/v1/models" to "Bearer sk-test", first.path to first.getHeader("Authorization"))
        assertEquals("/api/v0/models", web.takeRequest().path)
    }

    @Test
    fun modelsOfOtherServers() = runBlocking {
        answer("""{"data":null}""")
        answer("not found", 404)
        assertEquals(emptyList<ModelInfo>(), server.models(to))

        answer("""{"data":[{"id":"m","architecture":{"input_modalities":["text","image"]}}]}""")
        assertEquals(listOf(ModelInfo("m", null, true)), server.models(Connection("${to.address}/api/v1", "")))
        web.takeRequest(); web.takeRequest()
        assertNull("no key, no header", web.takeRequest().getHeader("Authorization"))
    }

    @Test
    fun errorsAreExplained() {
        answer("""{"error":{"message":"bad key"}}""", 401)
        assertEquals("The server answered with an error (401): bad key", problem { server.models(to) })
        answer("""{"error":"Unexpected endpoint"}""")
        assertTrue(problem { server.models(to) }.endsWith("did not return a list of models: Unexpected endpoint"))
        answer("model crashed", 500)
        assertTrue(problem { server.chat(to, "m", emptyList(), 0.7) {} }.endsWith("(500): model crashed"))
        assertTrue(problem { server.models(Connection("my computer", "")) }.startsWith("This is not a complete address"))
        val key = problem { server.models(Connection(to.address, "sk-\nsecret")) }
        assertFalse("the key must not be shown", "secret" in key)
        val closed = MockWebServer().apply { start() }.run { port.also { shutdown() } }
        assertTrue(problem { server.models(Connection("http://localhost:$closed", "")) }.startsWith("localhost can't be reached"))
    }

    @Test
    fun aReplyIsStreamed() = runBlocking {
        val usage = """data: {"choices":[],"usage":{"completion_tokens":42},"stats":{"tokens_per_second":12.5}}"""
        answer(": hello\n\n" + delta("reasoning_content", "hmm") + delta("content", "caf\u00e9 ") + delta("content", "\uD83D\uDE00") + usage + "\n\ndata: [DONE]\n\n" + delta("content", "late"))
        val seen = mutableListOf<String>()
        val reply = server.chat(to, "m", listOf(Turn("system", "Be brief."), Turn("user", "hi", listOf(byteArrayOf(1, 2)))), 0.5) { seen += it }
        assertEquals(listOf("", "caf\u00e9 ", "caf\u00e9 \uD83D\uDE00"), seen)
        assertEquals(Triple("caf\u00e9 \uD83D\uDE00", 42L, 12.5), Triple(reply.text, reply.tokens, reply.speed))

        val sent = JSONObject(web.takeRequest().body.readUtf8())
        assertEquals("m" to 0.5, sent.getString("model") to sent.getDouble("temperature"))
        val messages = sent.getJSONArray("messages")
        assertEquals("Be brief.", messages.getJSONObject(0).getString("content"))
        val parts = messages.getJSONObject(1).getJSONArray("content")
        assertEquals("hi", parts.getJSONObject(0).getString("text"))
        assertEquals("data:image/jpeg;base64,AQI=", parts.getJSONObject(1).getJSONObject("image_url").getString("url"))
    }

    @Test
    fun rejectedSettingsAreLeftOut() = runBlocking {
        answer("""{"error":{"message":"Unsupported value: temperature"}}""", 400)
        answer("""{"error":{"message":"Unknown field: stream_options"}}""", 422)
        answer(delta("content", "ok"))
        assertEquals("ok", server.chat(to, "m", emptyList(), 0.7) {}.text)
        val sent = List(3) { JSONObject(web.takeRequest().body.readUtf8()) }
        assertEquals(listOf(true to true, false to true, false to false), sent.map { it.has("temperature") to it.has("stream_options") })

        answer("""{"error":{"message":"context length exceeded"}}""", 400)
        assertTrue(problem { server.chat(to, "m", emptyList(), 0.7) {} }.endsWith("context length exceeded"))
    }

    @Test
    fun brokenRepliesAreErrors() {
        answer(delta("content", "par") + """data: {"error":{"message":"model crashed"}}""" + "\n\n")
        assertEquals("The server reported an error: model crashed", problem { server.chat(to, "m", emptyList(), 0.7) {} })
        answer("""{"not":"a stream"}""")
        assertEquals("The server sent an empty reply.", problem { server.chat(to, "m", emptyList(), 0.7) {} })
    }

    @Test
    fun repliesArriveInPiecesAndCanBeStopped() = runBlocking {
        // MockWebServer would hold back the first piece until it has the rest.
        val socket = ServerSocket(0)
        val disconnected = CompletableDeferred<Unit>()
        thread {
            socket.accept().use { client ->
                client.getInputStream().read(ByteArray(10_000))
                client.getOutputStream().write(("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n" + delta("content", "first")).toByteArray())
                try {
                    while (client.getInputStream().read() >= 0) {}
                } catch (_: IOException) {
                    // This is how Windows reports it.
                }
                disconnected.complete(Unit)
            }
        }
        val first = CompletableDeferred<String>()
        val job = launch(Dispatchers.Default) { server.chat(Connection("http://localhost:${socket.localPort}", ""), "m", emptyList(), 0.7) { first.complete(it) } }
        withTimeout(5000) {
            assertEquals("first", first.await())
            job.cancelAndJoin()
            disconnected.await()
        }
        socket.close()
    }

    @Test
    fun silenceCanBeStoppedToo() = runBlocking {
        web.enqueue(MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE))
        val job = async(Dispatchers.Default) { server.models(to) }
        web.takeRequest()
        withTimeout(5000) { job.cancelAndJoin() }
        assertTrue(job.isCancelled)
    }

    @Test
    fun redirectsNeverLoseEncryption() {
        web.enqueue(MockResponse().setResponseCode(302).setHeader("Location", "https://localhost:1/v1/models"))
        // Neither direction is followed, which also covers https to http.
        assertTrue("(302)" in problem { server.models(to) })
        assertEquals(1, web.requestCount)
    }

    @Test
    fun speedIgnoresTheFirstToken() {
        val reader = ReplyReader()
        for (i in 0..100) reader.add(delta("content", "x").trim(), i * 40L)
        assertEquals(25.0, reader.speed(), 0.001)
        val short = ReplyReader()
        short.add(delta("content", "x").trim(), 0)
        assertNull(short.speed())
    }
}
