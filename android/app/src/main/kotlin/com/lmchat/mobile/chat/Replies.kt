package com.lmchat.mobile.chat

import com.lmchat.mobile.data.Chat
import com.lmchat.mobile.data.Message
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.data.Store
import com.lmchat.mobile.net.ModelInfo
import com.lmchat.mobile.net.Reply
import com.lmchat.mobile.net.Server
import com.lmchat.mobile.net.Turn
import com.lmchat.mobile.text.withoutThoughts
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A reply that is being written. */
data class Running(
    val since: Long,
    /** The id of the reply that this one will replace */
    val instead: Long? = null,
    val text: String = "",
    val thinking: Boolean = false,
)

/** Gets replies from servers. They go on while the user looks at another chat or turns the phone. */
class Replies(private val scope: CoroutineScope, private val store: Store, private val server: Server) {
    private val jobs = ConcurrentHashMap<Long, Job>()

    private val runningState = MutableStateFlow<Map<Long, Running>>(emptyMap())
    /** By the id of their chat */
    val running: StateFlow<Map<Long, Running>> = runningState

    private val problemState = MutableStateFlow<Map<Long, String>>(emptyMap())
    /** Why the last reply of a chat did not work */
    val problems: StateFlow<Map<Long, String>> = problemState

    /** Saves a message and gets the reply to it. */
    fun send(chat: Chat, text: String, images: List<ByteArray>, model: ModelInfo?) = start(chat, model, null) {
        store.addMessage(chat.id, fromUser = true, text, images)
    }

    /** Gets another reply to the last message of the user. The old one is only deleted once there is a new one. */
    fun again(chat: Chat, model: ModelInfo?, instead: Long?) = start(chat, model, instead) {}

    fun stop(chat: Long) {
        jobs[chat]?.cancel()
    }

    /** Waits until what is there is saved. */
    suspend fun stopAll() {
        val all = jobs.values.toList()
        all.forEach { it.cancel() }
        all.joinAll()
    }

    fun forget(chat: Long) {
        stop(chat)
        problemState.update { it - chat }
    }

    private fun start(chat: Chat, info: ModelInfo?, instead: Long?, prepare: suspend () -> Unit) {
        val waiting = Running(System.currentTimeMillis(), instead)
        val job = scope.launch(start = CoroutineStart.LAZY) {
            var soFar = ""
            try {
                prepare()
                val reply = ask(chat, info, instead) { text ->
                    soFar = text
                    runningState.update { it + (chat.id to waiting.copy(text = text, thinking = withoutThoughts(text).isEmpty())) }
                }
                if (reply.text.isBlank()) throw Problem("The model only thought about it and wrote no reply.")
                save(chat, instead, reply)
            } catch (e: CancellationException) {
                // Keep what is there when the user stops it.
                withContext(NonCancellable) { keep(chat, instead, soFar) }
                throw e
            } catch (e: Problem) {
                keep(chat, instead, soFar)
                problemState.update { it + (chat.id to e.message.orEmpty()) }
            }
        }
        // Only one reply at a time in each chat
        if (jobs.putIfAbsent(chat.id, job) != null) return
        job.invokeOnCompletion {
            jobs.remove(chat.id)
            runningState.update { it - chat.id }
        }
        problemState.update { it - chat.id }
        runningState.update { it + (chat.id to waiting) }
        job.start()
    }

    private suspend fun save(chat: Chat, instead: Long?, reply: Reply) {
        if (instead != null) store.deleteMessage(instead)
        store.addMessage(chat.id, fromUser = false, reply.text, tokens = reply.tokens, speed = reply.speed)
    }

    private suspend fun keep(chat: Chat, instead: Long?, text: String) {
        if (text.isBlank()) return
        try {
            save(chat, instead, Reply(text, null, null))
        } catch (_: Problem) {
            // The chat was deleted in the meantime.
        }
    }

    private suspend fun ask(chat: Chat, info: ModelInfo?, instead: Long?, onText: (String) -> Unit): Reply {
        val model = chat.model ?: throw Problem("Pick a model first.")
        val connection = store.connection(chat.providerId ?: throw Problem("Pick a model first."))
        val size = chat.contextSize ?: ContextWindow.sizeFor(model, info?.contextSize)
        val messages = fitting(store.messages(chat.id).filter { it.id != instead }, chat.prompt, size)
        val turns = buildList {
            if (chat.prompt.isNotBlank()) add(Turn("system", chat.prompt))
            for (message in messages) add(turn(message, seesImages = info?.seesImages != false))
        }
        return server.chat(connection, model, turns, chat.temperature, onText)
    }

    private suspend fun turn(message: Message, seesImages: Boolean): Turn {
        if (!message.fromUser) return Turn("assistant", withoutThoughts(message.text).ifEmpty { message.text })
        if (message.images.isEmpty()) return Turn("user", message.text)
        if (!seesImages) return Turn("user", "${message.text}\n[image]".trim())
        return Turn("user", message.text, message.images.mapNotNull { store.image(it) })
    }

    companion object {
        fun tokensOf(message: Message) = ContextWindow.estimateTokens(message.text) + message.images.size * ContextWindow.TOKENS_PER_IMAGE

        /** The newest messages that fit, starting with one from the user, which many models insist on. */
        fun fitting(messages: List<Message>, prompt: String, size: Int): List<Message> {
            val budget = size - ContextWindow.roomForReply(size) - ContextWindow.estimateTokens(prompt)
            val first = ContextWindow.firstToSend(messages.map(::tokensOf), budget)
            return messages.drop(first).dropWhile { !it.fromUser }
        }
    }
}
