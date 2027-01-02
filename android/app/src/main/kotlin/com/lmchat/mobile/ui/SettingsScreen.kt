package com.lmchat.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat
import com.lmchat.mobile.chat.AutoLock
import com.lmchat.mobile.data.Assistant
import com.lmchat.mobile.data.Provider
import com.lmchat.mobile.data.Vault

/** A page that is opened from the settings */
sealed interface Page {
    data class EditServer(val provider: Provider?) : Page
    data class EditAssistant(val assistant: Assistant?) : Page
    data object Backup : Page
    data object Syncing : Page
    data object TurnOn : Page
    data object ChangePassphrase : Page
    data object TurnOff : Page
}

@Stable
class SettingsState {
    /** Null for the settings themselves */
    var page by mutableStateOf<Page?>(null)
}

@Composable
fun SettingsScreen(app: LmChat, state: SettingsState) {
    val close = { state.page = null }
    BackHandler(enabled = state.page != null, onBack = close)
    when (val page = state.page) {
        null -> Overview(app, state)
        is Page.EditServer -> ServerPage(app, page.provider, close)
        is Page.EditAssistant -> AssistantPage(app, page.assistant, close)
        Page.Backup -> BackupPage(app, close)
        Page.Syncing -> SyncPage(app, close)
        else -> EncryptionPage(app, page, close)
    }
}

@Composable
private fun Overview(app: LmChat, state: SettingsState) = SettingsPage("Settings", onBack = null) {
    val context = LocalContext.current
    val vault by app.store.vault.collectAsState()
    val providers by saved(app, null) { providers() }
    val assistants by saved(app, emptyList()) { assistants() }
    val backups by saved(app, null) { app.backups.status() }
    val computers by saved(app, emptyList()) { app.sync.computers() }

    Section("Servers") {
        for (provider in providers.orEmpty()) Entry(provider.name, provider.address) { state.page = Page.EditServer(provider) }
        if (providers?.isEmpty() == true) Explanation("LM Chat needs a server with language models, for example LM Studio on your computer.")
        TextButton(onClick = { state.page = Page.EditServer(null) }) { Text("Add a server") }
    }
    Section("Assistants") {
        Explanation("Instructions that you can choose in the settings of a chat, for example for a role or a style.")
        for (assistant in assistants) Entry(assistant.name, assistant.prompt) { state.page = Page.EditAssistant(assistant) }
        TextButton(onClick = { state.page = Page.EditAssistant(null) }) { Text("Add an assistant") }
    }
    Section("Your data") {
        val lastBackup = backups?.last?.let(::dateAndTime)
        Entry(
            "Backups",
            when {
                backups?.auto != true -> "Save your chats to a file, or import them"
                backups?.problem != null -> "The last automatic backup did not work"
                lastBackup != null -> "Automatic, the last one on $lastBackup"
                else -> "Automatic"
            },
        ) { state.page = Page.Backup }
        Entry("Sync with a computer", computers.joinToString { it.name }.ifEmpty { "Have the same chats in LM Chat on your computer" }) { state.page = Page.Syncing }
    }
    Section("Security") {
        if (vault == Vault.OFF) {
            Explanation("Chats are saved on this phone as plain text, which other apps can't read. With a passphrase, LM Chat also encrypts them. API keys are always encrypted.")
            TextButton(onClick = { state.page = Page.TurnOn }) { Text("Encrypt with a passphrase") }
        } else {
            val lockAfter by saved(app, null) { app.autoLock.minutes() }
            Explanation("Everything you write and receive is encrypted with your passphrase.")
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Lock after leaving the app", Modifier.weight(1f))
                lockAfter?.let { Choice(it, AutoLock.CHOICES, ::timeName) { chosen -> app.attempt { app.autoLock.setMinutes(chosen) } } }
            }
            OutlinedButton(onClick = { app.attempt { app.lock() } }) { Text("Lock now") }
            TextButton(onClick = { state.page = Page.ChangePassphrase }) { Text("Change the passphrase") }
            TextButton(onClick = { state.page = Page.TurnOff }) { Text("Turn encryption off") }
        }
    }
    Section("About") {
        val version = context.packageManager.getPackageInfo(context.packageName, 0).versionName
        Explanation("LM Chat $version. It only connects to the servers you add and collects no data.")
    }
}

private fun timeName(minutes: Int) = when (minutes) {
    AutoLock.NEVER -> "Never"
    0 -> "Immediately"
    1 -> "1 minute"
    60 -> "1 hour"
    else -> "$minutes minutes"
}

/** The frame of all pages in the settings */
@Composable
fun SettingsPage(title: String, onBack: (() -> Unit)?, content: @Composable ColumnScope.() -> Unit) = Column(Modifier.fillMaxSize()) {
    Bar(title = { Text(title) }, navigation = { if (onBack != null) IconAction(Icons.Back, "Back", onClick = onBack) })
    Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()), horizontalAlignment = Alignment.CenterHorizontally) {
        Column(Modifier.widthIn(max = 640.dp).fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp), content = content)
    }
}

@Composable
private fun Section(title: String, content: @Composable ColumnScope.() -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
    Text(title, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.primary)
    content()
}

@Composable
private fun Entry(name: String, details: String, onClick: () -> Unit) =
    Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, contentColor = MaterialTheme.colorScheme.onSurface, shape = MaterialTheme.shapes.medium) {
        Column(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 14.dp, vertical = 10.dp)) {
            Text(name, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(details, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }

@Composable
fun Explanation(text: String) = Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
