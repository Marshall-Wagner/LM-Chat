package com.lmchat.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat
import com.lmchat.mobile.crypto.Passphrase
import com.lmchat.mobile.data.Assistant
import com.lmchat.mobile.data.Connection
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.data.Provider
import com.lmchat.mobile.net.Address
import com.lmchat.mobile.net.SERVICES

private const val ON_THIS_PHONE = "This address means the phone itself. Enter the address of your computer instead, for example http://192.168.1.20:1234."
private const val EXPOSED = "This address starts with http:// and is outside your home network. Others could read your chats and the API key on the way. " +
    "Use an https:// address if there is one."

@Composable
fun ServerPage(app: LmChat, provider: Provider?, onClose: () -> Unit) = SettingsPage(if (provider == null) "Add a server" else "Server", onClose) {
    var service by remember { mutableStateOf(SERVICES.first()) }
    var name by remember { mutableStateOf(provider?.name ?: service.name) }
    var address by remember { mutableStateOf(provider?.address ?: service.address) }
    var key by remember { mutableStateOf("") }
    var removesKey by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    var tested by remember { mutableStateOf<String?>(null) }
    var isTesting by remember { mutableStateOf(false) }
    var isDeleting by remember { mutableStateOf(false) }

    /** Null keeps the saved key. */
    fun newKey() = key.trim().ifEmpty { if (removesKey) "" else null }

    fun save() {
        problem = Address.problem(address)
        if (problem != null) return
        app.attempt {
            val id = app.store.saveProvider(provider?.id, name.trim().ifEmpty { "Server" }, address.trim(), newKey())
            app.models.forget(id)
            onClose()
            app.models.load(id)
        }
    }

    fun test() {
        problem = Address.problem(address)
        if (problem != null) return
        isTesting = true
        tested = null
        app.attempt {
            try {
                val saved = if (provider != null) app.store.connection(provider.id).key else ""
                val count = app.test(Connection(address.trim(), newKey() ?: saved)).size
                tested = if (count == 1) "It works. The server has 1 model." else "It works. The server has $count models."
            } catch (e: Problem) {
                problem = e.message
            } finally {
                isTesting = false
            }
        }
    }

    if (provider == null) {
        Choice(service, SERVICES, { it.name }) {
            service = it
            name = it.name
            address = it.address
            problem = null
            tested = null
        }
        if (service.note.isNotEmpty()) Explanation(service.note)
    }
    OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), label = { Text("Name") }, singleLine = true)
    OutlinedTextField(
        value = address,
        onValueChange = {
            address = it
            tested = null
        },
        modifier = Modifier.fillMaxWidth(),
        label = { Text("Address") },
        singleLine = true,
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
    )
    if (Address.isThisPhone(address)) Warning(ON_THIS_PHONE) else if (Address.problem(address) == null && Address.isExposed(address)) Warning(EXPOSED)
    val hasKey = provider?.hasKey == true && !removesKey
    SecretField(
        value = key,
        onChange = {
            key = it
            tested = null
        },
        label = "API key",
        modifier = Modifier.fillMaxWidth(),
        hint = when {
            hasKey -> "A key is saved. Leave this empty to keep it."
            provider == null && service.keys.isNotEmpty() -> "You get one at ${service.keys}"
            else -> "Leave this empty if the server doesn't need one."
        },
    )
    if (hasKey) TextButton(onClick = { removesKey = true }) { Text("Remove the saved key") }
    problem?.let { ProblemCard(it, Modifier.fillMaxWidth()) }
    tested?.let { Text(it, color = MaterialTheme.colorScheme.primary) }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(onClick = ::save) { Text("Save") }
        OutlinedButton(onClick = ::test, enabled = !isTesting) { Text(if (isTesting) "Testing" else "Test") }
    }
    if (provider != null) {
        TextButton(onClick = { isDeleting = true }) { Text("Delete this server", color = MaterialTheme.colorScheme.error) }
        if (isDeleting) {
            Confirm("Delete this server?", "Its address and API key will be gone. Chats are kept.", "Delete", onDismiss = { isDeleting = false }) {
                app.attempt {
                    app.store.deleteProvider(provider.id)
                    app.models.forget(provider.id)
                    onClose()
                }
            }
        }
    }
}

@Composable
private fun Warning(text: String) = Text(text, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)

@Composable
fun AssistantPage(app: LmChat, assistant: Assistant?, onClose: () -> Unit) = SettingsPage(if (assistant == null) "Add an assistant" else "Assistant", onClose) {
    var name by remember { mutableStateOf(assistant?.name.orEmpty()) }
    var prompt by remember { mutableStateOf(assistant?.prompt.orEmpty()) }
    var isDeleting by remember { mutableStateOf(false) }

    OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), label = { Text("Name") }, singleLine = true)
    OutlinedTextField(
        value = prompt,
        onValueChange = { prompt = it },
        modifier = Modifier.fillMaxWidth(),
        label = { Text("Instructions for the model") },
        placeholder = { Text("You are a patient teacher. Explain things step by step.") },
        minLines = 5,
    )
    Button(
        onClick = {
            app.attempt {
                app.store.saveAssistant(assistant?.id, name.trim(), prompt.trim())
                onClose()
            }
        },
        enabled = name.isNotBlank() && prompt.isNotBlank(),
    ) { Text("Save") }
    if (assistant != null) {
        TextButton(onClick = { isDeleting = true }) { Text("Delete this assistant", color = MaterialTheme.colorScheme.error) }
        if (isDeleting) {
            Confirm("Delete this assistant?", "Chats that use it keep its instructions.", "Delete", onDismiss = { isDeleting = false }) {
                app.attempt {
                    app.store.deleteAssistant(assistant.id)
                    onClose()
                }
            }
        }
    }
}

/** Turns encryption on or off, or changes the passphrase. */
@Composable
fun EncryptionPage(app: LmChat, page: Page, onClose: () -> Unit) {
    val title = when (page) {
        Page.TurnOn -> "Encrypt with a passphrase"
        Page.ChangePassphrase -> "Change the passphrase"
        else -> "Turn encryption off"
    }
    SettingsPage(title, onClose) {
        var old by remember { mutableStateOf("") }
        var new by remember { mutableStateOf("") }
        var again by remember { mutableStateOf("") }
        var problem by remember { mutableStateOf<String?>(null) }
        var isWorking by remember { mutableStateOf(false) }
        val needsOld = page != Page.TurnOn
        val needsNew = page != Page.TurnOff

        fun go() {
            problem = if (needsNew) Passphrase.problem(new) ?: if (new != again) "The two passphrases are not the same." else null else null
            if (problem != null || isWorking) return
            isWorking = true
            app.attempt {
                try {
                    when (page) {
                        Page.TurnOn -> app.store.encrypt(new)
                        Page.ChangePassphrase -> app.store.changePassphrase(old, new)
                        else -> app.store.stopEncrypting(old)
                    }
                    onClose()
                } catch (e: Problem) {
                    problem = e.message
                } finally {
                    isWorking = false
                }
            }
        }

        if (page == Page.TurnOn) {
            Explanation(
                "Chats, pictures, translations, assistants, server addresses and API keys are encrypted with AES-256. You need the passphrase whenever LM Chat is locked. " +
                    "Nobody can recover it, so write it down in a safe place. Names of models, languages and times stay readable.",
            )
        } else if (page == Page.TurnOff) {
            Explanation("Everything except API keys is saved as plain text again.")
        }
        if (needsOld) SecretField(old, { old = it }, if (needsNew) "Current passphrase" else "Passphrase", Modifier.fillMaxWidth(), onDone = if (needsNew) null else ::go)
        if (needsNew) {
            SecretField(new, { new = it }, "New passphrase", Modifier.fillMaxWidth(), hint = "At least ${Passphrase.MIN_LENGTH} characters. Four or more random words are a good choice.")
            SecretField(again, { again = it }, "New passphrase again", Modifier.fillMaxWidth(), onDone = ::go)
        }
        problem?.let { ProblemCard(it, Modifier.fillMaxWidth()) }
        Button(onClick = ::go, enabled = !isWorking && (!needsOld || old.isNotEmpty()) && (!needsNew || new.isNotEmpty())) {
            Text(if (isWorking) "Working on it" else if (page == Page.TurnOn) "Encrypt" else if (page == Page.TurnOff) "Turn off" else "Change")
        }
    }
}
