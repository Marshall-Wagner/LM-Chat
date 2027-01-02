package com.lmchat.mobile

import android.app.Application
import android.os.Build
import android.provider.Settings
import com.lmchat.mobile.chat.AutoLock
import com.lmchat.mobile.chat.Models
import com.lmchat.mobile.chat.Replies
import com.lmchat.mobile.chat.Translator
import com.lmchat.mobile.data.Backups
import com.lmchat.mobile.data.Connection
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.data.Store
import com.lmchat.mobile.data.Vault
import com.lmchat.mobile.net.Server
import com.lmchat.mobile.sync.Sync
import kotlin.time.Duration.Companion.minutes
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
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

    /** The name of this phone, for backups and for computers it is paired with */
    private val device by lazy { Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)?.trim()?.ifEmpty { null } ?: Build.MODEL }
    val backups by lazy { Backups(this, store, device) }
    val sync by lazy { Sync(store, device) }

    /** Whether the user is looking at the app */
    val visible = MutableStateFlow(false)

    /** Short messages at the bottom of the screen */
    val notices = MutableSharedFlow<String>(extraBufferCapacity = 4, onBufferOverflow = BufferOverflow.DROP_OLDEST)

    override fun onCreate() {
        super.onCreate()
        scope.launch {
            combine(replies.running, translator.work) { _, _ -> isBusy() }.distinctUntilChanged().collect { if (!it) ReplyService.stop(this@LmChat) }
        }
        scope.launch {
            combine(visible, store.vault) { isVisible, vault -> isVisible && (vault == Vault.OFF || vault == Vault.OPEN) }.distinctUntilChanged().collectLatest { isInUse ->
                while (isInUse) {
                    // What has begun goes on if the user leaves.
                    scope.launch { catchUp() }.join()
                    delay(15.minutes)
                }
            }
        }
    }

    /** What the app does by itself while it is in use. */
    private suspend fun catchUp() {
        try {
            val knownProblem = backups.status().problem
            try {
                backups.automatic(asked = false)
            } catch (e: Problem) {
                // It is tried again and again, but the user only needs to hear of it once.
                if (knownProblem == null) notices.tryEmit("The automatic backup did not work. ${e.message}")
            }
            if (sync.isAutomatic()) {
                for (computer in sync.computers()) {
                    try {
                        sync.sync(computer)
                    } catch (_: Problem) {
                        // The page for syncing shows it.
                    }
                }
            }
        } catch (_: Problem) {
            // The app was locked in the meantime.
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
