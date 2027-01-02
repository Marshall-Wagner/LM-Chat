package com.lmchat.mobile.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SmallFloatingActionButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat
import com.lmchat.mobile.chat.Running
import com.lmchat.mobile.data.Message
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.text.Document
import com.lmchat.mobile.text.splitDocuments
import com.lmchat.mobile.text.withoutThoughts
import java.util.Locale

@Composable
fun MessageList(
    app: LmChat,
    chat: Long,
    messages: List<Message>,
    running: Running?,
    problem: String?,
    onQuote: (String) -> Unit,
    onAgain: () -> Unit,
) = key(chat) {
    val visible = messages.filter { it.id != running?.instead }
    // Right after it was saved, a reply can be in both places for a moment.
    val live = running?.takeIf { visible.lastOrNull()?.fromUser == true }
    val list = rememberLazyListState()
    var follows by remember { mutableStateOf(true) }
    val sent = visible.lastOrNull { it.fromUser }?.id
    val end = visible.size + (if (live != null) 1 else 0) + (if (problem != null) 1 else 0)

    // New text is followed until the user scrolls up, and again once they are back at the end.
    LaunchedEffect(list) { snapshotFlow { list.isScrollInProgress }.collect { follows = !it && !list.canScrollForward } }
    LaunchedEffect(sent) { follows = true }
    LaunchedEffect(list) {
        snapshotFlow { list.layoutInfo.viewportSize.height }.collect { if (follows) list.requestScrollToItem((list.layoutInfo.totalItemsCount - 1).coerceAtLeast(0)) }
    }
    if (follows) SideEffect { list.requestScrollToItem(end) }

    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        LazyColumn(
            Modifier.fillMaxSize(),
            state = list,
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            items(visible, key = { it.id }) { message ->
                Box(Modifier.widthIn(max = 840.dp).fillMaxWidth().padding(bottom = 14.dp)) {
                    if (message.fromUser) {
                        FromUser(app, message)
                    } else {
                        val isLast = message === visible.last()
                        FromModel(app, message, onQuote, onAgain = onAgain.takeIf { isLast && running == null && problem == null })
                    }
                }
            }
            if (live != null) {
                item(key = "live") {
                    Column(Modifier.widthIn(max = 840.dp).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        val text = withoutThoughts(live.text)
                        if (text.isNotEmpty()) MarkdownText(text)
                        Waiting(if (text.isNotEmpty()) "Writing" else if (live.thinking) "Thinking" else "Waiting for the server", live.since)
                    }
                }
            }
            if (problem != null) {
                item(key = "problem") { ProblemCard(problem, Modifier.widthIn(max = 840.dp).fillMaxWidth(), if (running == null) "Try again" else null, onAgain) }
            }
            item(key = "end") { Spacer(Modifier.height(1.dp)) }
        }
        if (!follows && list.canScrollForward) {
            SmallFloatingActionButton(onClick = { follows = true }, Modifier.align(Alignment.BottomEnd).padding(12.dp)) {
                Icon(Icons.Down, contentDescription = "Go to the end")
            }
        }
    }
}

@Composable
private fun FromUser(app: LmChat, message: Message) {
    val context = LocalContext.current
    val (documents, text) = remember(message.text) { splitDocuments(message.text) }
    Column(Modifier.fillMaxWidth().padding(start = 40.dp), horizontalAlignment = Alignment.End) {
        StoredPictures(app, message)
        for (document in documents) AttachedDocument(document)
        if (text.isNotEmpty()) {
            Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = RoundedCornerShape(18.dp, 18.dp, 4.dp, 18.dp)) {
                SelectionContainer { Text(text, Modifier.padding(horizontal = 14.dp, vertical = 10.dp)) }
            }
            SmallAction("Copy") { context.copyText(text) }
        }
    }
}

/** How much of a document is shown, in characters. All of it could be a whole book. */
private const val SHOWN = 5000

/** A tap shows its text. */
@Composable
private fun AttachedDocument(document: Document) {
    var isOpen by remember { mutableStateOf(false) }
    Surface(Modifier.padding(bottom = 6.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = MaterialTheme.shapes.medium) {
        Column(Modifier.clickable { isOpen = !isOpen }.padding(horizontal = 14.dp, vertical = 10.dp)) {
            Text(document.name)
            Text(document.pages, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (isOpen) {
                val text = if (document.text.length > SHOWN) document.text.take(SHOWN) + "\n\n[The rest is only shown on the computer]" else document.text
                Text(text, Modifier.padding(top = 8.dp), style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@Composable
private fun FromModel(app: LmChat, message: Message, onQuote: (String) -> Unit, onAgain: (() -> Unit)?) {
    val context = LocalContext.current
    val text = remember(message.text) { withoutThoughts(message.text).ifEmpty { message.text } }
    Column(Modifier.fillMaxWidth()) {
        StoredPictures(app, message)
        SelectionContainer { MarkdownText(text) }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            SmallAction("Copy") { context.copyText(text) }
            SmallAction("Quote") { onQuote(text) }
            if (onAgain != null) SmallAction("Try again", onAgain)
            Spacer(Modifier.weight(1f))
            val numbers = listOfNotNull(message.tokens?.let { "$it tokens" }, message.speed?.let { String.format(Locale.US, "%.1f tokens/s", it) })
            Text(numbers.joinToString(", "), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun StoredPictures(app: LmChat, message: Message) {
    if (message.images.isEmpty()) return
    Row(Modifier.horizontalScroll(rememberScrollState()).padding(bottom = 6.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for (image in message.images) StoredPicture(app, image)
    }
}

@Composable
private fun StoredPicture(app: LmChat, id: Long) {
    val file by produceState<ByteArray?>(null, id) {
        value = try {
            app.store.image(id)
        } catch (_: Problem) {
            null
        }
    }
    // The space is taken from the start, so that the chat doesn't jump.
    Box(Modifier.size(140.dp)) { file?.let { Picture(it, Modifier.fillMaxSize()) } }
}
