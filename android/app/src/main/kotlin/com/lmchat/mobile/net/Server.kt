package com.lmchat.mobile.net

import com.lmchat.mobile.data.Connection
import com.lmchat.mobile.data.Problem
import java.io.IOException
import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.util.Base64
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

data class ModelInfo(
    val id: String,
    /** Null if the server doesn't say. */
    val contextSize: Int?,
    /** Whether it can look at pictures. Null if the server doesn't say. */
    val seesImages: Boolean?,
)

/** One message of a request. Pictures are JPEG files. */
class Turn(val role: String, val text: String, val images: List<ByteArray> = emptyList())

class Reply(val text: String, val tokens: Long?, val speed: Double?)

/** Talks to servers that work like OpenAI's, which nearly all of them do. */
class Server {
    private val client = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        // A server at home may have to load the model before it answers.
        .readTimeout(10, TimeUnit.MINUTES)
        .writeTimeout(60, TimeUnit.SECONDS)
        // Never go on from https to http, where others could read along.
        .followSslRedirects(false)
        .build()

    suspend fun models(to: Connection): List<ModelInfo> {
        val address = Address.endpoint(to.address, "models")
        // Anthropic's model list is not part of its OpenAI-compatible interface.
        val request = if (Address.isOnHost(to.address, "api.anthropic.com")) {
            request("$address?limit=1000").header("x-api-key", to.key).header("anthropic-version", "2023-06-01")
        } else {
            request(address).withKey(to.key)
        }
        val body = send(request.build()) { response ->
            val body = json(response.body.string())
            if (!response.isSuccessful) throw Problem("The server answered with an error (${response.code}): ${ReplyReader.errorOf(body)}")
            body
        }
        // Some servers answer unknown addresses with an error that looks like a success. An
        // empty list may be null, so only if it is missing altogether, something is wrong.
        if (!body.has("data")) throw Problem("This address did not return a list of models: ${ReplyReader.errorOf(body)}")
        val models = body.objects("data").mapNotNull { model ->
            val id = model.optString("id").ifEmpty { return@mapNotNull null }
            val size = listOf("max_context_length", "context_length", "context_window", "n_ctx").firstNotNullOfOrNull { model.size(it) }
            ModelInfo(id, size, seesImages(model))
        }
        return withDetails(models, to)
    }

    /** LM Studio says more about its models in another place. */
    private suspend fun withDetails(models: List<ModelInfo>, to: Connection): List<ModelInfo> {
        val address = Address.lmStudioModels(to.address) ?: return models
        val details = try {
            send(request(address).withKey(to.key).build()) { json(it.body.string()) }.objects("data").associateBy { it.optString("id") }
        } catch (_: Problem) {
            return models
        }
        return models.mapNotNull { model ->
            val detail = details[model.id] ?: return@mapNotNull model
            // These turn text into numbers for a search and can't chat.
            if (detail.optString("type") == "embeddings") return@mapNotNull null
            model.copy(contextSize = model.contextSize ?: loadedSize(detail), seesImages = model.seesImages ?: seesImages(detail))
        }
    }

    /**
     * Streams a reply. `onText` gets everything so far whenever there is more, and an empty text
     * while the model is thinking. Settings that the server rejects are left out, and the request
     * is sent again.
     */
    suspend fun chat(to: Connection, model: String, turns: List<Turn>, temperature: Double, onText: (String) -> Unit): Reply {
        val payload = JSONObject()
            .put("model", model)
            .put("messages", JSONArray(turns.map(::message)))
            .put("temperature", temperature)
            .put("stream", true)
            .put("stream_options", JSONObject().put("include_usage", true))
        while (true) {
            val request = request(Address.endpoint(to.address, "chat/completions")).withKey(to.key)
                .post(payload.toString().toRequestBody(JSON))
                .build()
            val reply = send(request) { response ->
                if (response.isSuccessful) return@send read(response, onText)
                val raw = response.body.string()
                val canRetry = response.code == 400 || response.code == 422
                if (!canRetry || !dropRejected(payload, raw)) {
                    val error = ReplyReader.errorOf(json(raw)).takeIf { it != "unknown error" } ?: raw.take(300)
                    throw Problem("The server answered with an error (${response.code}): $error")
                }
                null
            }
            if (reply != null) return reply
        }
    }

    private fun read(response: Response, onText: (String) -> Unit): Reply {
        val reader = ReplyReader()
        val source = response.body.source()
        while (true) {
            val line = source.readUtf8Line() ?: break
            val event = try {
                reader.add(line, System.nanoTime() / 1_000_000)
            } catch (e: ReplyReader.ServerError) {
                throw Problem("The server reported an error: ${e.message}")
            }
            when (event) {
                ReplyReader.Event.TEXT, ReplyReader.Event.THINKING -> onText(reader.text())
                ReplyReader.Event.END -> break
                else -> {}
            }
        }
        if (reader.isEmpty) throw Problem("The server sent an empty reply.")
        return Reply(reader.text(), reader.tokens(), reader.speed())
    }

    /** Sends a request in the background. Cancelling the coroutine also ends the connection. */
    private suspend fun <T> send(request: Request, read: (Response) -> T): T = withContext(Dispatchers.IO) {
        coroutineScope {
            val call = client.newCall(request)
            val watcher = launch(start = CoroutineStart.UNDISPATCHED) {
                try {
                    awaitCancellation()
                } finally {
                    call.cancel()
                }
            }
            try {
                call.execute().use(read)
            } catch (e: IOException) {
                currentCoroutineContext().ensureActive()
                throw Problem(explain(e, request.url.host))
            } finally {
                watcher.cancel()
            }
        }
    }

    private fun explain(e: IOException, host: String): String = when (e) {
        is UnknownHostException -> "There is no server called $host. Check the address and your connection."
        is ConnectException, is NoRouteToHostException, is SocketTimeoutException ->
            "$host can't be reached. Is the server running, and is this phone in the same network?"
        is SSLException -> "No secure connection to $host: ${e.message}"
        else -> "The connection to $host broke off: ${e.message}"
    }

    companion object {
        private val JSON = "application/json".toMediaType()

        /** Parts of a request that some servers reject and that a chat works without. */
        private val OPTIONAL = listOf("temperature", "stream_options")

        private fun request(address: String): Request.Builder = try {
            Request.Builder().url(address)
        } catch (_: IllegalArgumentException) {
            throw Problem("This is not a complete address: $address")
        }

        private fun Request.Builder.withKey(key: String) = try {
            if (key.isEmpty()) this else header("Authorization", "Bearer $key")
        } catch (_: IllegalArgumentException) {
            // OkHttp's own message would show the key.
            throw Problem("The API key contains characters that can't be sent. Enter it again in Settings.")
        }

        private fun json(text: String?): JSONObject = try {
            JSONObject(text.orEmpty())
        } catch (_: JSONException) {
            JSONObject()
        }

        private fun JSONObject.objects(field: String): List<JSONObject> {
            val list = optJSONArray(field) ?: return emptyList()
            return (0 until list.length()).mapNotNull(list::optJSONObject)
        }

        private fun JSONObject.size(field: String): Int? = optInt(field).takeIf { it > 0 }

        private fun message(turn: Turn): JSONObject {
            val message = JSONObject().put("role", turn.role)
            if (turn.images.isEmpty()) return message.put("content", turn.text)
            val parts = JSONArray()
            if (turn.text.isNotEmpty()) parts.put(JSONObject().put("type", "text").put("text", turn.text))
            for (image in turn.images) {
                val address = "data:image/jpeg;base64," + Base64.getEncoder().encodeToString(image)
                parts.put(JSONObject().put("type", "image_url").put("image_url", JSONObject().put("url", address)))
            }
            return message.put("content", parts)
        }

        /** LM Studio marks these models with a type, OpenRouter lists what they accept. */
        internal fun seesImages(model: JSONObject): Boolean? {
            when (model.optString("type")) {
                "vlm" -> return true
                "llm" -> return false
            }
            val inputs = model.optJSONObject("architecture")?.optJSONArray("input_modalities") ?: return null
            return (0 until inputs.length()).any { inputs.optString(it) == "image" }
        }

        /**
         * A model that LM Studio has loaded usually runs with a smaller window than it could. How
         * small is only known once it is loaded.
         */
        internal fun loadedSize(model: JSONObject): Int? {
            val most = model.size("max_context_length")
            if (model.optString("state") == "not-loaded") return most?.coerceAtMost(32_768)
            return model.size("loaded_context_length") ?: most
        }

        /**
         * Removes the optional parts that an error is about, or all of them if it doesn't name
         * one. Returns whether anything was removed.
         */
        internal fun dropRejected(payload: JSONObject, error: String): Boolean {
            val text = error.lowercase()
            val vague = "unsupported parameter" in text || "unknown parameter" in text
            val rejected = OPTIONAL.filter { it in text }.ifEmpty { if (vague) OPTIONAL else emptyList() }
            return rejected.count { payload.remove(it) != null } > 0
        }
    }
}
