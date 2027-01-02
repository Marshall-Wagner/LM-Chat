package com.lmchat.mobile.ui

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.sync.Computer
import com.lmchat.mobile.sync.PairingCode
import com.lmchat.mobile.sync.Synced

@Composable
fun SyncPage(app: LmChat, onClose: () -> Unit) = SettingsPage("Sync with a computer", onClose) {
    val computers by saved(app, null) { app.sync.computers() }
    val isAutomatic by saved(app, true) { app.sync.isAutomatic() }
    val working by app.sync.working.collectAsState()
    val problems by app.sync.problems.collectAsState()
    var isPairing by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf<Computer?>(null) }

    fun sync(computer: Computer) = app.attempt {
        try {
            app.notices.tryEmit(inWords(app.sync.sync(computer)))
        } catch (_: Problem) {
            // It is shown below the computer.
        }
    }

    Explanation(
        "Keeps chats, translations and your own assistants the same here and in LM Chat on your computer, and adds servers that one of them doesn't have yet. " +
            "Both have to be in the same home network. Everything goes directly from one to the other and is encrypted on the way. " +
            "API keys are only synced if you allow that on the computer. Agents are not synced.",
    )
    val known = computers ?: return@SettingsPage
    for (computer in known) {
        Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, contentColor = MaterialTheme.colorScheme.onSurface, shape = MaterialTheme.shapes.medium) {
            Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(computer.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Explanation(computer.last?.let { "Last synced: ${dateAndTime(it)}" } ?: "Not synced yet")
                problems[computer.id]?.let { ProblemCard(it, Modifier.fillMaxWidth()) }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = { sync(computer) }, enabled = working == null) { Text(if (working == computer.id) "Syncing" else "Sync now") }
                    TextButton(onClick = { removing = computer }) { Text("Remove", color = MaterialTheme.colorScheme.error) }
                }
            }
        }
    }
    if (known.isNotEmpty()) {
        SwitchRow("Also sync by itself while LM Chat is open", isAutomatic) { on -> app.attempt { app.sync.setAutomatic(on) } }
    }
    if (known.isEmpty() || isPairing) {
        Pairing(app) { computer ->
            isPairing = false
            sync(computer)
        }
    } else {
        OutlinedButton(onClick = { isPairing = true }) { Text("Pair another computer") }
    }

    removing?.let { computer ->
        Confirm("Remove ${computer.name}?", "The phone will no longer sync with it. Chats stay on both. Remove the phone in the settings on the computer as well.", "Remove", onDismiss = { removing = null }) {
            app.attempt { app.sync.forget(computer) }
        }
    }
}

private fun inWords(synced: Synced): String {
    val here = synced.here.copy(unreadable = 0).inWords()
    val there = synced.there.copy(unreadable = 0).inWords()
    val news = listOfNotNull(here.takeIf { it.isNotEmpty() }?.let { "New on this phone: $it." }, there.takeIf { it.isNotEmpty() }?.let { "New on the computer: $it." })
    val skipped = if (synced.here.unreadable > 0) " ${synced.here.unreadable} messages are too large for a phone." else ""
    return news.joinToString(" ").ifEmpty { "Both have the same chats." } + skipped
}

@Composable
private fun Pairing(app: LmChat, onPaired: (Computer) -> Unit) {
    val context = LocalContext.current
    var typed by remember { mutableStateOf("") }
    var isScanning by remember { mutableStateOf(false) }
    var isWorking by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }

    fun pair(code: PairingCode) {
        if (isWorking) return
        isWorking = true
        isScanning = false
        problem = null
        app.attempt {
            try {
                onPaired(app.sync.pair(code))
            } catch (e: Problem) {
                problem = e.message
            } finally {
                isWorking = false
            }
        }
    }

    val permission = rememberLauncherForActivityResult(RequestPermission()) { isAllowed ->
        isScanning = isAllowed
        if (!isAllowed) problem = "LM Chat may not use the camera. Type the code instead, or allow the camera for LM Chat in the settings of your phone."
    }

    Text("1. Open LM Chat on your computer.\n2. In its settings, go to \"Sync with your phone\", turn it on and click \"Pair a phone\".\n3. Scan the picture there, or type the code next to it.")
    if (isScanning) {
        Scanner(
            Modifier.fillMaxWidth().aspectRatio(1f),
            onText = { text -> PairingCode.read(text)?.let(::pair) },
            onProblem = {
                isScanning = false
                problem = "The camera can't be used right now. Type the code instead."
            },
        )
        TextButton(onClick = { isScanning = false }) { Text("Stop scanning") }
    } else {
        Button(
            onClick = {
                problem = null
                if (context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) isScanning = true else permission.launch(Manifest.permission.CAMERA)
            },
            enabled = !isWorking,
        ) { Text("Scan the picture") }
    }
    OutlinedTextField(
        typed,
        { typed = it },
        Modifier.fillMaxWidth(),
        label = { Text("Code") },
        singleLine = true,
        textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters, autoCorrectEnabled = false, keyboardType = KeyboardType.Password),
    )
    OutlinedButton(
        onClick = { PairingCode.read(typed)?.let(::pair) ?: run { problem = "There is a typing error in this code. It has ${PairingCode.LENGTH} letters and digits." } },
        enabled = !isWorking && typed.isNotBlank(),
    ) { Text(if (isWorking) "Pairing" else "Pair") }
    problem?.let { ProblemCard(it, Modifier.fillMaxWidth()) }
}
