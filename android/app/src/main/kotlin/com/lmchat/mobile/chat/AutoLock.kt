package com.lmchat.mobile.chat

import android.os.SystemClock
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.data.Store
import com.lmchat.mobile.data.Vault
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/** Locks the app some time after the user left it or turned off the screen. */
class AutoLock(
    private val scope: CoroutineScope,
    private val store: Store,
    private val isBusy: () -> Boolean,
    private val lock: suspend () -> Unit,
) {
    private var leftAt: Long? = null
    private var timer: Job? = null

    @Volatile
    private var isPicking = false

    private val coveredState = MutableStateFlow(false)
    /** Nothing may be shown until it is clear whether the app has to be locked. */
    val covered: StateFlow<Boolean> = coveredState

    suspend fun minutes(): Int = store.setting(SETTING)?.toIntOrNull() ?: DEFAULT
    suspend fun setMinutes(minutes: Int) = store.saveSetting(SETTING, "$minutes")

    /** Choosing a picture happens in another app. That must not lock this one right away. */
    fun expectReturn() {
        isPicking = true
    }

    fun left() {
        leftAt = SystemClock.elapsedRealtime()
        timer?.cancel()
        timer = scope.launch {
            delay(limit() ?: return@launch)
            // The user should find the whole reply when they come back.
            while (isBusy()) delay(1.seconds)
            lock()
        }
    }

    fun returned() {
        timer?.cancel()
        val away = (SystemClock.elapsedRealtime() - (leftAt ?: return)).milliseconds
        leftAt = null
        if (store.vault.value != Vault.OPEN) {
            isPicking = false
            return
        }
        // The timer stands still while the phone sleeps, so look at the clock as well.
        coveredState.value = true
        scope.launch {
            val limit = limit()
            isPicking = false
            if (limit != null && away >= limit && !isBusy()) lock()
            coveredState.value = false
        }
    }

    private suspend fun limit(): Duration? {
        val chosen = try {
            minutes()
        } catch (_: Problem) {
            DEFAULT
        }
        if (chosen == NEVER) return null
        return if (isPicking) maxOf(chosen.minutes, 5.minutes) else chosen.minutes
    }

    companion object {
        const val NEVER = -1
        val CHOICES = listOf(0, 1, 5, 10, 15, 60, NEVER)
        private const val DEFAULT = 5
        private const val SETTING = "lock_after"
    }
}
