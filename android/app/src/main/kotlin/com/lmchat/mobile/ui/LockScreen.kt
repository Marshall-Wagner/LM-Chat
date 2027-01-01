package com.lmchat.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import com.lmchat.mobile.data.Problem

@Composable
fun LockScreen(app: LmChat) {
    var passphrase by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    var working by remember { mutableStateOf(false) }
    var forgotten by remember { mutableStateOf(false) }

    fun unlock() {
        if (working || passphrase.isEmpty()) return
        working = true
        problem = null
        app.attempt {
            try {
                app.store.unlock(passphrase)
            } catch (e: Problem) {
                problem = e.message
            } finally {
                working = false
            }
        }
    }

    Column(
        Modifier.fillMaxSize().systemBarsPadding().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
    ) {
        Icon(Icons.Lock, contentDescription = null, Modifier.size(48.dp), tint = MaterialTheme.colorScheme.primary)
        Text("LM Chat is locked", style = MaterialTheme.typography.headlineSmall)
        SecretField(
            value = passphrase,
            onChange = { passphrase = it },
            label = "Passphrase",
            modifier = Modifier.widthIn(max = 420.dp).fillMaxWidth(),
            problem = problem,
            onDone = ::unlock,
        )
        Button(onClick = ::unlock, enabled = !working && passphrase.isNotEmpty()) { Text(if (working) "Unlocking" else "Unlock") }
        if (forgotten) {
            Text(
                "Without the passphrase, nobody can read what is saved here. To start over, delete the storage of LM Chat in the Android settings. All chats are gone then.",
                Modifier.widthIn(max = 420.dp),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
        } else {
            TextButton(onClick = { forgotten = true }) { Text("I forgot it") }
        }
    }
}
