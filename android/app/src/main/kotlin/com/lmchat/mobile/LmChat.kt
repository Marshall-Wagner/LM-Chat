package com.lmchat.mobile

import android.app.Application
import com.lmchat.mobile.chat.AutoLock
import com.lmchat.mobile.chat.Models
import com.lmchat.mobile.chat.Replies
import com.lmchat.mobile.chat.Translator
import com.lmchat.mobile.data.Connection
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.data.Store
import com.lmchat.mobile.net.Server
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

/** What all screens share. It lives as long as the app does. */
class LmChat : Application() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val server = Server()

    val store by lazy { Store(this) }
    val models by lazy { Models(store, server) }
    val replies by lazy { Replies(scope, store, server) }
    val translator by lazy { Translator(scope, store, server) }
    val autoLock by lazy { AutoLock(scope, store, ::isBusy, ::lock) }

    /** Short messages at the bottom of the screen */
    val notices = MutableSharedFlow<String>(extraBufferCapacity = 4, onBufferOverflow = BufferOverflow.DROP_OLDEST)

    override fun onCreate() {
        super.onCreate()
        scope.launch {
            combine(replies.running, translator.work) { _, _ -> isBusy() }.distinctUntilChanged().collect { if (!it) ReplyService.stop(this@LmChat) }
        }
    }

    /** Whether a server is writing something. */
    fun isBusy() = replies.running.value.isNotEmpty() || translator.work.value.running

    /** Does something that goes on even if the screen changes, and tells the user if it didn't work. */
    fun attempt(work: suspend () -> Unit): Job = scope.launch(Dispatchers.Main.immediate) {
        try {
            work()
        } catch (e: Problem) {
            notices.tryEmit(e.message.orEmpty())
        }
    }

    suspend fun test(to: Connection) = server.models(to)

    /** What is being written has to be saved before the key is gone. */
    suspend fun lock() {
        replies.stopAll()
        translator.clear()
        store.lock()
    }
}
