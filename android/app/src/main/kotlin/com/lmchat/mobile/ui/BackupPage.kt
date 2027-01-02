package com.lmchat.mobile.ui

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.CreateDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat
import com.lmchat.mobile.crypto.VaultKeys
import com.lmchat.mobile.data.Backups
import java.text.DateFormat
import java.time.LocalDate
import java.util.Date

/** What is being imported. Without a summary, the user has to enter its code. */
private class Chosen(val file: Uri, val code: String?, val summary: Backups.Summary?)

@Composable
fun BackupPage(app: LmChat, onClose: () -> Unit) = SettingsPage("Backups", onClose) {
    val status by saved(app, null) { app.backups.status() }
    var newCode by remember { mutableStateOf<String?>(null) }
    var shownCode by remember { mutableStateOf<String?>(null) }
    var chosen by remember { mutableStateOf<Chosen?>(null) }
    var working by remember { mutableStateOf("") }

    fun run(label: String, work: suspend () -> Unit) {
        working = label
        app.attempt {
            try {
                work()
            } finally {
                working = ""
            }
        }
    }

    val saver = rememberLauncherForActivityResult(CreateDocument(Backups.TYPE)) { file ->
        if (file != null) {
            run("save") {
                val counts = app.backups.export(file)
                app.notices.tryEmit("Saved a backup with ${counts.inWords().ifEmpty { "nothing in it yet" }}." + if (counts.unreadable > 0) " ${counts.unreadable} entries could not be decrypted and are not in it." else "")
            }
        }
    }
    val opener = rememberLauncherForActivityResult(OpenDocument()) { file ->
        if (file != null) run("import") { chosen = Chosen(file, null, app.backups.look(file, null)) }
    }
    val folders = rememberLauncherForActivityResult(OpenDocumentTree()) { folder ->
        if (folder != null) {
            run("auto") {
                app.backups.setFolder(folder)
                if (app.backups.automatic(asked = true)) app.notices.tryEmit("The first automatic backup is done.")
            }
        }
    }

    /** Files are chosen in another app. */
    fun elsewhere(open: () -> Unit) {
        app.autoLock.expectReturn()
        open()
    }

    Explanation(
        "A backup is a file with your chats, translations and assistants, and the addresses of your servers. It is encrypted with a code of ${VaultKeys.CODE_LENGTH} digits. " +
            "API keys and other settings are not in it. Files work on Android, Windows and Linux.",
    )
    val current = status ?: return@SettingsPage
    val isIdle = working.isEmpty()
    newCode?.let { code ->
        NewCode(code, isIdle, onCancel = { newCode = null }) {
            run("code") {
                app.backups.saveCode(code)
                newCode = null
                app.notices.tryEmit("The code is saved. You can make backups now.")
            }
        }
        return@SettingsPage
    }

    fun makeCode() {
        shownCode = null
        newCode = VaultKeys.newBackupCode()
    }
    if (current.ready) {
        Button(onClick = { elsewhere { saver.launch("lm-chat-${LocalDate.now()}${Backups.END}") } }, enabled = isIdle) { Text(if (working == "save") "Saving" else "Save a backup") }
    } else {
        Button(onClick = ::makeCode, enabled = isIdle) { Text("Set up backups") }
    }
    OutlinedButton(onClick = { elsewhere { opener.launch(arrayOf("*/*")) } }, enabled = isIdle) { Text(if (working == "import") "Reading" else "Import a backup") }
    if (current.ready) {
        TextButton(onClick = { if (shownCode != null) shownCode = null else app.attempt { shownCode = app.backups.code() } }) { Text(if (shownCode != null) "Hide the code" else "Show the code") }
        shownCode?.let {
            CodeGroups(it)
            TextButton(onClick = ::makeCode, enabled = isIdle) { Text("Make a new code") }
            Explanation("Backups you already have keep their old code.")
        }

        SwitchRow("Back up once a day while you use LM Chat", current.auto, enabled = isIdle) { on ->
            if (on && current.folder == null) {
                elsewhere { folders.launch(null) }
            } else {
                run("auto") {
                    app.backups.setAuto(on)
                    if (on) app.backups.automatic(asked = true)
                }
            }
        }
        if (current.auto) {
            Text("Folder: ${current.folder}")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { elsewhere { folders.launch(null) } }, enabled = isIdle) { Text("Change the folder") }
                OutlinedButton(onClick = { run("auto") { if (app.backups.automatic(asked = true)) app.notices.tryEmit("Backed up.") } }, enabled = isIdle) {
                    Text(if (working == "auto") "Working" else "Back up now")
                }
            }
            current.problem?.let { ProblemCard(it, Modifier.fillMaxWidth()) }
            current.last?.let { Explanation("Last backup: ${dateAndTime(it)}") }
        }
        Explanation(
            "LM Chat keeps the newest ${Backups.KEPT} and deletes older ones, so a chat you delete is gone from them after a while. Nothing is backed up while LM Chat is locked. " +
                "If the phone is lost, a folder on it is lost too, so copy a backup to another device now and then.",
        )
    }

    chosen?.let { file ->
        ImportDialog(
            file,
            isIdle = isIdle,
            onDismiss = { chosen = null },
            onCode = { code -> run("import") { chosen = Chosen(file.file, code, app.backups.look(file.file, code)) } },
            onImport = {
                run("import") {
                    val counts = app.backups.import(file.file, file.code)
                    chosen = null
                    app.notices.tryEmit(counts.copy(unreadable = 0).inWords().let { if (it.isEmpty()) "Everything in this backup is here already." else "Imported $it." })
                }
            },
        )
    }
}

@Composable
private fun NewCode(code: String, isIdle: Boolean, onCancel: () -> Unit, onUse: () -> Unit) {
    var isWritten by remember(code) { mutableStateOf(false) }
    Text("Write this code down and keep it somewhere other than this phone, for example on paper or in a password manager. Nobody can open your backups without it, and it can't be recovered.")
    CodeGroups(code)
    Row(
        Modifier.fillMaxWidth().toggleable(isWritten, role = Role.Checkbox, onValueChange = { isWritten = it }).padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Checkbox(isWritten, onCheckedChange = null)
        Text("I have written it down")
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(onClick = onUse, enabled = isWritten && isIdle) { Text("Use this code") }
        TextButton(onClick = onCancel, enabled = isIdle) { Text("Cancel") }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CodeGroups(code: String) = Surface(Modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = MaterialTheme.shapes.medium) {
    FlowRow(
        Modifier.padding(16.dp).semantics(mergeDescendants = true) { contentDescription = "Backup code" },
        horizontalArrangement = Arrangement.spacedBy(20.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        maxItemsInEachRow = 3,
    ) {
        for (group in code.chunked(5)) Text(group, style = MaterialTheme.typography.titleLarge, fontFamily = FontFamily.Monospace)
    }
}

@Composable
private fun ImportDialog(chosen: Chosen, isIdle: Boolean, onDismiss: () -> Unit, onCode: (String) -> Unit, onImport: () -> Unit) {
    var typed by remember { mutableStateOf("") }
    val digits = Backups.digits(typed)
    AlertDialog(
        onDismissRequest = { if (isIdle) onDismiss() },
        title = { Text("Import a backup") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                if (chosen.summary != null) {
                    Text("From ${chosen.summary.device}, ${dateAndTime(chosen.summary.createdAt)}: ${chosen.summary.counts.inWords().ifEmpty { "nothing for a phone" }}.")
                    Explanation("Only what is missing here is added, also chats that you deleted since. Nothing that is here gets lost. Agents from a computer are left out.")
                    if (chosen.summary.counts.unreadable > 0) Explanation("${chosen.summary.counts.unreadable} messages are too large for a phone.")
                } else {
                    OutlinedTextField(
                        typed,
                        { typed = it },
                        label = { Text("The code of this backup") },
                        supportingText = { Text("${typed.count(Char::isDigit)} of ${VaultKeys.CODE_LENGTH} digits") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    )
                }
            }
        },
        confirmButton = {
            if (chosen.summary != null) {
                TextButton(onClick = onImport, enabled = isIdle) { Text(if (isIdle) "Import" else "Importing") }
            } else {
                TextButton(onClick = { digits?.let(onCode) }, enabled = isIdle && digits != null) { Text(if (isIdle) "Open" else "Opening") }
            }
        },
        dismissButton = { TextButton(onClick = onDismiss, enabled = isIdle) { Text("Cancel") } },
    )
}

@Composable
fun SwitchRow(label: String, on: Boolean, enabled: Boolean = true, onChange: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().toggleable(on, enabled, Role.Switch, onValueChange = onChange).padding(vertical = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(12.dp),
) {
    Text(label, Modifier.weight(1f))
    Switch(on, onCheckedChange = null, enabled = enabled)
}

fun dateAndTime(time: Long): String = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(time))
