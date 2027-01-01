package com.lmchat.mobile.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat
import com.lmchat.mobile.chat.ModelList
import com.lmchat.mobile.net.ModelInfo
import kotlinx.coroutines.launch

/** A model on one of the servers */
data class Pick(val provider: Long, val model: String) {
    override fun toString() = "$provider/$model"

    companion object {
        /** Names of models can contain slashes as well. */
        fun parse(text: String): Pick? = text.substringBefore('/').toLongOrNull()?.let { Pick(it, text.substringAfter('/')) }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ModelSheet(app: LmChat, current: Pick?, onDismiss: () -> Unit, onAddServer: () -> Unit, onPick: (Pick) -> Unit) {
    val providers by saved(app, null) { providers() }
    val lists by app.models.all.collectAsState()
    var search by remember { mutableStateOf("") }
    val ids = providers?.map { it.id }
    LaunchedEffect(ids) { ids?.forEach { launch { app.models.load(it) } } }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxHeight(0.85f).padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(search, { search = it }, Modifier.fillMaxWidth(), label = { Text("Search models") }, singleLine = true)
            LazyColumn(Modifier.weight(1f)) {
                for (provider in providers.orEmpty()) {
                    val list = lists[provider.id] ?: ModelList(loading = true)
                    val found = list.models.filter { model -> search.trim().split(' ').all { model.id.contains(it, ignoreCase = true) } }
                    item(key = "server ${provider.id}") {
                        Row(Modifier.fillMaxWidth().padding(top = 12.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text(provider.name, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
                            if (list.loading) CircularProgressIndicator(Modifier.padding(start = 8.dp).size(14.dp), strokeWidth = 2.dp)
                        }
                    }
                    if (list.problem != null) {
                        item(key = "problem ${provider.id}") {
                            ProblemCard(list.problem, Modifier.fillMaxWidth(), "Try again") { app.attempt { app.models.load(provider.id) } }
                        }
                    } else if (!list.loading && found.isEmpty()) {
                        item(key = "empty ${provider.id}") {
                            Text(
                                if (list.models.isEmpty()) "This server has no models." else "Nothing found.",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                    items(found, key = { "${provider.id}/${it.id}" }) { model ->
                        val pick = Pick(provider.id, model.id)
                        ModelRow(model, selected = pick == current) { onPick(pick) }
                    }
                }
                if (providers?.isEmpty() == true) {
                    item(key = "none") {
                        Column(Modifier.fillMaxWidth().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            Text("There is no server yet.")
                            Button(onClick = onAddServer) { Text("Add a server") }
                        }
                    }
                } else if (providers != null) {
                    item(key = "add") { TextButton(onClick = onAddServer) { Text("Add another server") } }
                }
            }
        }
    }
}

@Composable
private fun ModelRow(model: ModelInfo, selected: Boolean, onClick: () -> Unit) =
    Row(Modifier.fillMaxWidth().selectable(selected, onClick = onClick).padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(model.id, maxLines = 2, overflow = TextOverflow.Ellipsis)
            val details = listOfNotNull(model.contextSize?.let { "${shortSize(it)} context" }, if (model.seesImages == true) "can look at pictures" else null)
            if (details.isNotEmpty()) {
                Text(details.joinToString(", "), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        if (selected) Icon(Icons.Check, contentDescription = null, Modifier.padding(start = 8.dp).width(24.dp), tint = MaterialTheme.colorScheme.primary)
    }

/** The chosen model, small enough to go below a title. Tapping it lets the user choose another one. */
@Composable
fun ModelLine(model: String?, onClick: () -> Unit) =
    Row(Modifier.clickable(onClickLabel = "Choose a model", onClick = onClick).padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(
            model?.substringAfterLast('/') ?: "Choose a model",
            Modifier.weight(1f, fill = false),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.primary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Icon(Icons.Down, contentDescription = null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.primary)
    }
