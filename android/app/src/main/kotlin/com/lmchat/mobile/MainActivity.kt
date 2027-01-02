package com.lmchat.mobile

import android.os.Build
import android.os.Bundle
import android.view.WindowManager.LayoutParams.FLAG_SECURE
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.lifecycleScope
import com.lmchat.mobile.data.Vault
import com.lmchat.mobile.ui.App
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val app get() = application as LmChat

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        app.attempt { app.store.open() }
        lifecycleScope.launch { app.store.vault.collect { hideFromOverview(it == Vault.OPEN || it == Vault.LOCKED) } }
        setContent { App(app) }
    }

    override fun onStart() {
        super.onStart()
        app.autoLock.returned()
        app.visible.value = true
        ReplyService.stop(this)
    }

    override fun onStop() {
        super.onStop()
        app.visible.value = false
        if (isChangingConfigurations) return
        if (app.isBusy()) ReplyService.start(this)
        app.autoLock.left()
    }

    /** With a passphrase, the list of recent apps must not show chats. */
    private fun hideFromOverview(hide: Boolean) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            setRecentsScreenshotEnabled(!hide)
        } else {
            window.setFlags(if (hide) FLAG_SECURE else 0, FLAG_SECURE)
        }
    }
}
