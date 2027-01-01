package com.lmchat.mobile.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.NavigationDrawerItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat
import com.lmchat.mobile.data.Chat

/** The list on the left side with all chats */
@Composable
fun ChatList(app: LmChat, current: Chat, onOpen: (Chat) -> Unit, onNew: () -> Unit, onRenamed: (Chat) -> Unit, onDeleted: (Chat) -> Unit) {
    val chats by saved(app, emptyList()) { chats() }
    val running by app.replies.running.collectAsState()
    var renaming by remember { mutableStateOf<Chat?>(null) }
    var deleting by remember { mutableStateOf<Chat?>(null) }

    ModalDrawerSheet {
        Text("LM Chat", Modifier.padding(horizontal = 28.dp, vertical = 16.dp), style = MaterialTheme.typography.titleLarge)
        LazyColumn(contentPadding = PaddingValues(horizontal = 12.dp)) {
            item(key = "new") {
                NavigationDrawerItem(label = { Text("New chat") }, icon = { Icon(Icons.Add, contentDescription = null) }, selected = false, onClick = onNew)
            }
            items(chats, key = { it.id }) { chat ->
                NavigationDrawerItem(
                    label = { Text(chat.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    selected = chat.id == current.id,
                    onClick = { onOpen(chat) },
                    badge = {
                        var open by remember { mutableStateOf(false) }
                        Box {
                            IconAction(Icons.More, "Options for ${chat.title}") { open = true }
                            DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                                DropdownMenuItem(text = { Text("Rename") }, onClick = {
                                    open = false
                                    renaming = chat
                                })
                                DropdownMenuItem(text = { Text("Delete") }, onClick = {
                                    open = false
                                    deleting = chat
                                })
                            }
                        }
                    },
                    icon = if (chat.id in running) ({ Icon(Icons.History, contentDescription = "Waiting for a reply") }) else null,
                )
            }
        }
    }

    renaming?.let { chat ->
        Rename(chat.title, onDismiss = { renaming = null }) { title ->
            renaming = null
            app.attempt {
                val renamed = chat.copy(title = title)
                app.store.saveChat(renamed)
                onRenamed(renamed)
            }
        }
    }
    deleting?.let { chat ->
        Confirm("Delete this chat?", "\"${chat.title}\" and all its messages will be gone.", "Delete", onDismiss = { deleting = null }) {
            app.replies.forget(chat.id)
            app.attempt {
                app.store.deleteChat(chat.id)
                onDeleted(chat)
            }
        }
    }
}

@Composable
private fun Rename(title: String, onDismiss: () -> Unit, onRename: (String) -> Unit) {
    var name by remember { mutableStateOf(title) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Rename chat") },
        text = { OutlinedTextField(name, { name = it }, label = { Text("Name") }, singleLine = true) },
        confirmButton = { TextButton(onClick = { onRename(name.trim()) }, enabled = name.isNotBlank()) { Text("Save") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
