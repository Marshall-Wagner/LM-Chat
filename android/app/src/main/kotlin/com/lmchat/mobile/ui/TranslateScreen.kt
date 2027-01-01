package com.lmchat.mobile.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat
import com.lmchat.mobile.chat.ContextWindow
import com.lmchat.mobile.chat.Translator
import com.lmchat.mobile.data.Translation

private const val FROM = "translate_from"
private const val TO = "translate_to"
private const val MODEL = "translate_model"

/** What is on the translation screen. It is kept when another tab is opened. */
@Stable
class TranslationState {
    /** Empty if the model should find out. */
    var from by mutableStateOf("")
    var to by mutableStateOf("English")
    var text by mutableStateOf("")
    var pick by mutableStateOf<Pick?>(null)
    var isLoaded = false
}

@Composable
fun TranslateScreen(app: LmChat, state: TranslationState, onAddServer: () -> Unit) {
    val context = LocalContext.current
    val focus = LocalFocusManager.current
    val work by app.translator.work.collectAsState()
    val models by app.models.all.collectAsState()
    var choosesModel by remember { mutableStateOf(false) }
    var showsHistory by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        if (state.isLoaded) return@LaunchedEffect
        state.isLoaded = true
        app.attempt {
            app.store.setting(FROM)?.let { state.from = it }
            app.store.setting(TO)?.let { state.to = it }
            val known = app.store.providers().map { it.id }
            state.pick = listOf(MODEL, "chat_model").firstNotNullOfOrNull { name -> app.store.setting(name)?.let(Pick::parse)?.takeIf { it.provider in known } }
        }
    }
    LaunchedEffect(state.pick?.provider) { state.pick?.let { app.models.load(it.provider) } }

    fun choose(from: String, to: String) {
        state.from = from
        state.to = to
        app.attempt {
            app.store.saveSetting(FROM, from)
            app.store.saveSetting(TO, to)
        }
    }

    fun translate() {
        val pick = state.pick
        if (pick == null) {
            choosesModel = true
            return
        }
        focus.clearFocus()
        app.translator.start(pick.provider, pick.model, state.from, state.to, state.text.trim())
    }

    Column(Modifier.fillMaxSize()) {
        Bar(
            title = {
                Column {
                    Text("Translate", style = MaterialTheme.typography.titleMedium)
                    ModelLine(state.pick?.model) { choosesModel = true }
                }
            },
        ) { IconAction(Icons.History, "History") { showsHistory = true } }
        Column(
            Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Choice(state.from, listOf("") + Translator.LANGUAGES, { it.ifEmpty { "Detect language" } }, Modifier.weight(1f), !work.running, fills = true) { choose(it, state.to) }
                IconAction(Icons.Swap, "Swap languages", enabled = state.from.isNotEmpty() && !work.running) {
                    if (work.result.isNotEmpty()) {
                        val source = state.text
                        state.text = work.result
                        app.translator.show(source)
                    }
                    choose(state.to, state.from)
                }
                Choice(state.to, Translator.LANGUAGES, { it }, Modifier.weight(1f), !work.running, fills = true) { choose(state.from, it) }
            }
            OutlinedTextField(
                value = state.text,
                onValueChange = { state.text = it },
                modifier = Modifier.fillMaxWidth(),
                label = { Text("Text to translate") },
                minLines = 4,
                maxLines = 12,
            )
            // The translation needs about as much room as the text.
            val size = remember(models, state.pick) { state.pick?.let { ContextWindow.sizeFor(it.model, app.models.find(it.provider, it.model)?.contextSize) } }
            if (size != null && ContextWindow.estimateTokens(state.text) * 2 > size) {
                Text(
                    "This text may be too long for the model (${shortSize(size)} context). Translate it in parts.",
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            if (work.running) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Button(onClick = app.translator::stop) { Text("Stop") }
                    Waiting(if (work.result.isNotEmpty()) "Translating" else if (work.thinking) "Thinking" else "Waiting for the server", work.since)
                }
            } else {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = ::translate, enabled = state.text.isNotBlank()) { Text("Translate") }
                    if (state.text.isNotEmpty() || work.result.isNotEmpty()) {
                        TextButton(onClick = {
                            state.text = ""
                            app.translator.show("")
                        }) { Text("Clear") }
                    }
                }
            }
            work.problem?.let { ProblemCard(it, Modifier.fillMaxWidth()) }
            if (work.result.isNotEmpty()) {
                Surface(
                    Modifier.fillMaxWidth(),
                    color = MaterialTheme.colorScheme.surfaceContainerHigh,
                    contentColor = MaterialTheme.colorScheme.onSurface,
                    shape = MaterialTheme.shapes.medium,
                ) {
                    Column(Modifier.padding(start = 14.dp, end = 14.dp, top = 14.dp)) {
                        SelectionContainer { Text(work.result) }
                        SmallAction("Copy") { context.copyText(work.result) }
                    }
                }
            }
        }
    }

    if (choosesModel) {
        ModelSheet(app, state.pick, onDismiss = { choosesModel = false }, onAddServer) { pick ->
            choosesModel = false
            state.pick = pick
            app.attempt { app.store.saveSetting(MODEL, "$pick") }
        }
    }
    if (showsHistory) {
        History(app, onDismiss = { showsHistory = false }) {
            showsHistory = false
            state.text = it.source
            choose(it.from, it.to)
            app.translator.show(it.result)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun History(app: LmChat, onDismiss: () -> Unit, onOpen: (Translation) -> Unit) {
    val translations by saved(app, null) { translations() }
    var asksToClear by remember { mutableStateOf(false) }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxHeight(0.85f).padding(horizontal = 16.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("History", Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleMedium)
                if (!translations.isNullOrEmpty()) TextButton(onClick = { asksToClear = true }) { Text("Delete all") }
            }
            if (translations?.isEmpty() == true) Text("There are no translations yet.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            LazyColumn {
                items(translations.orEmpty(), key = { it.id }) { translation ->
                    Row(Modifier.fillMaxWidth().clickable { onOpen(translation) }.padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                if (translation.from.isEmpty()) "To ${translation.to}" else "${translation.from} to ${translation.to}",
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.primary,
                            )
                            Text(translation.source, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text(translation.result, maxLines = 2, overflow = TextOverflow.Ellipsis, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        IconAction(Icons.Close, "Delete this translation") { app.attempt { app.store.deleteTranslation(translation.id) } }
                    }
                    HorizontalDivider()
                }
            }
        }
    }
    if (asksToClear) {
        Confirm("Delete the history?", "All saved translations will be gone.", "Delete all", onDismiss = { asksToClear = false }) { app.attempt { app.store.deleteTranslation(null) } }
    }
}
