package com.lmchat.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.data.Store
import com.lmchat.mobile.data.Vault

private enum class Tab(val label: String, val icon: ImageVector) {
    CHAT("Chat", Icons.Chat),
    TRANSLATE("Translate", Icons.Translate),
    SETTINGS("Settings", Icons.Settings),
}

@Composable
fun App(app: LmChat) = LmChatTheme {
    val vault by app.store.vault.collectAsState()
    val asks by app.store.asks.collectAsState()
    val covered by app.autoLock.covered.collectAsState()
    val notices = remember { SnackbarHostState() }
    LaunchedEffect(Unit) { app.notices.collect { notices.showSnackbar(it, withDismissAction = true) } }
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Box {
            when (vault) {
                Vault.UNKNOWN -> {}
                Vault.LOCKED -> LockScreen(app)
                // What is typed and opened in there is forgotten when the app is locked.
                Vault.OFF, Vault.OPEN -> if (asks && vault == Vault.OFF) FirstStart(app) else Main(app)
            }
            SnackbarHost(notices, Modifier.align(Alignment.BottomCenter).imePadding().padding(bottom = 80.dp))
            if (covered) Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {}
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Main(app: LmChat) {
    var tab by remember { mutableStateOf(Tab.CHAT) }
    val chat = remember { ChatState() }
    val translation = remember { TranslationState() }
    val settings = remember { SettingsState() }
    fun addServer() {
        settings.page = Page.EditServer(null)
        tab = Tab.SETTINGS
    }

    BackHandler(enabled = tab != Tab.CHAT) { tab = Tab.CHAT }
    Column(Modifier.fillMaxSize().imePadding()) {
        Box(Modifier.weight(1f)) {
            when (tab) {
                Tab.CHAT -> ChatScreen(app, chat, ::addServer)
                Tab.TRANSLATE -> TranslateScreen(app, translation, ::addServer)
                Tab.SETTINGS -> SettingsScreen(app, settings)
            }
        }
        if (!WindowInsets.isImeVisible) {
            NavigationBar {
                for (entry in Tab.entries) {
                    NavigationBarItem(
                        selected = tab == entry,
                        onClick = { tab = entry },
                        icon = { Icon(entry.icon, contentDescription = null) },
                        label = { Text(entry.label) },
                    )
                }
            }
        }
    }
}

/** Something from the store. It is read again whenever anything in there changes. */
@Composable
fun <T> saved(app: LmChat, initial: T, vararg keys: Any?, load: suspend Store.() -> T): State<T> {
    val changes by app.store.changes.collectAsState()
    return produceState(initial, changes, *keys) {
        try {
            value = app.store.load()
        } catch (e: Problem) {
            // While it is being locked, this is no surprise.
            if (app.store.vault.value != Vault.LOCKED) app.notices.tryEmit(e.message.orEmpty())
        }
    }
}
