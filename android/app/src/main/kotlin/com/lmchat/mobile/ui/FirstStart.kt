package com.lmchat.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat

/** Asks new users once whether they want a passphrase. */
@Composable
fun FirstStart(app: LmChat) {
    var isTyping by remember { mutableStateOf(false) }
    if (isTyping) {
        BackHandler { isTyping = false }
        Box(Modifier.fillMaxSize().navigationBarsPadding().imePadding()) { EncryptionPage(app, Page.TurnOn) { isTyping = false } }
        return
    }
    Column(
        Modifier.fillMaxSize().systemBarsPadding().verticalScroll(rememberScrollState()).padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
    ) {
        val width = Modifier.widthIn(max = 420.dp).fillMaxWidth()
        Icon(Icons.Lock, contentDescription = null, Modifier.size(48.dp), tint = MaterialTheme.colorScheme.primary)
        Text("Do you want to encrypt your chats?", width, style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center)
        for (text in listOf(
            "Your chats are saved on this phone, where other apps can't read them. With a passphrase, LM Chat also encrypts them. You then need it whenever LM Chat is locked.",
            "If you forget the passphrase, nobody can recover your chats.",
            "You can change this in Settings at any time.",
        )) {
            Text(text, width, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
        }
        OutlinedButton(onClick = { isTyping = true }, width) { Text("Set a passphrase") }
        OutlinedButton(onClick = { app.attempt { app.store.skipPassphrase() } }, width) { Text("Not now") }
    }
}
