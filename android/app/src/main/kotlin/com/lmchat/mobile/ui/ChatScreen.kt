package com.lmchat.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia.ImageOnly
import androidx.compose.foundation.Image
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat
import com.lmchat.mobile.chat.ContextWindow
import com.lmchat.mobile.chat.Pictures
import com.lmchat.mobile.chat.Replies
import com.lmchat.mobile.chat.Running
import com.lmchat.mobile.data.Chat
import com.lmchat.mobile.data.Message
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.net.ModelInfo
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.launch

private const val LAST_MODEL = "chat_model"
private const val MAX_PICTURES = 4

/** What is on the chat screen. It is kept when another tab is opened. */
@Stable
class ChatState {
    var chat by mutableStateOf(Chat())
        private set
    var draft by mutableStateOf(TextFieldValue())
    val pictures = mutableStateListOf<ByteArray>()

    fun open(other: Chat) {
        chat = other
        draft = TextFieldValue()
        pictures.clear()
    }

    /** The next chat goes on with the same model. */
    fun new() = open(Chat(providerId = chat.providerId, model = chat.model))

    /** For changes to the chat that is open. */
    fun update(changed: Chat) {
        chat = changed
    }

    fun write(text: String) {
        draft = TextFieldValue(text, TextRange(text.length))
    }
}

/** Messages and the reply that is being written. They change together, so that no reply is missing or shown twice. */
private class Shown(val messages: List<Message>, val running: Running?)

@Composable
fun ChatScreen(app: LmChat, state: ChatState, onAddServer: () -> Unit) {
    val chat = state.chat
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    var choosesModel by remember { mutableStateOf(false) }
    var showsSettings by remember { mutableStateOf(false) }

    val models by app.models.all.collectAsState()
    val problems by app.replies.problems.collectAsState()
    val providers by saved(app, null) { providers() }
    val info = remember(models, chat.providerId, chat.model) { app.models.find(chat.providerId, chat.model) }
    val shown = shownMessages(app, chat.id)
    val isRunning = shown?.running != null

    LaunchedEffect(Unit) {
        if (chat.model != null) return@LaunchedEffect
        app.attempt {
            val last = app.store.setting(LAST_MODEL)?.let(Pick::parse) ?: return@attempt
            val current = state.chat
            if (current.model == null && app.store.providers().any { it.id == last.provider }) {
                state.update(current.copy(providerId = last.provider, model = last.model))
            }
        }
    }
    // A backup or a computer can have changed the chat that is open.
    val merges by app.store.merges.collectAsState()
    LaunchedEffect(merges) {
        val open = state.chat
        if (merges == 0 || open.id == 0L) return@LaunchedEffect
        app.attempt {
            val saved = app.store.chat(open.id)
            if (state.chat === open) if (saved == null) state.new() else state.update(saved)
        }
    }
    // LM Studio only tells how much fits into a chat once the model is loaded, which the first message does.
    LaunchedEffect(chat.providerId, isRunning) { if (!isRunning) chat.providerId?.let { app.models.load(it) } }

    fun change(changed: Chat) {
        state.update(changed)
        if (changed.id != 0L) app.attempt { app.store.saveChat(changed) }
    }

    fun send() {
        val text = state.draft.text.trim()
        val pictures = state.pictures.toList()
        if (isRunning || (text.isEmpty() && pictures.isEmpty())) return
        // Chats from another device can use a server that this phone doesn't know.
        if (chat.model == null || chat.providerId == null) {
            choosesModel = true
            return
        }
        // Cleared right away, so that a second tap can't send it again.
        state.write("")
        state.pictures.clear()
        app.attempt {
            try {
                val saved = if (chat.id != 0L) chat else chat.copy(title = titleOf(text)).let { it.copy(id = app.store.saveChat(it)) }
                if (state.chat === chat) state.update(saved)
                app.replies.send(saved, text, pictures, info)
            } catch (e: Problem) {
                state.write(text)
                state.pictures += pictures
                throw e
            }
        }
    }

    BackHandler(enabled = drawer.isOpen) { scope.launch { drawer.close() } }
    ModalNavigationDrawer(
        drawerState = drawer,
        // Swiping to open it would get in the way of going back and of wide tables.
        gesturesEnabled = drawer.isOpen,
        drawerContent = {
            ChatList(app, chat, onOpen = {
                state.open(it)
                scope.launch { drawer.close() }
            }, onNew = {
                state.new()
                scope.launch { drawer.close() }
            }, onRenamed = { if (it.id == state.chat.id) state.update(state.chat.copy(title = it.title)) }, onDeleted = { if (it.id == state.chat.id) state.new() })
        },
    ) {
        Column(Modifier.fillMaxSize()) {
            Bar(
                title = {
                    Column {
                        Text(chat.title.ifEmpty { "New chat" }, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        ModelLine(chat.model) { choosesModel = true }
                    }
                },
                navigation = { IconAction(Icons.Menu, "Chats") { scope.launch { drawer.open() } } },
            ) {
                IconAction(Icons.Tune, "Chat settings") { showsSettings = true }
                IconAction(Icons.Add, "New chat", enabled = chat.id != 0L) { state.new() }
            }
            Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
                if (chat.id == 0L) {
                    Welcome(hasServer = providers?.isNotEmpty(), onAddServer)
                } else if (shown != null) {
                    MessageList(
                        app = app,
                        chat = chat.id,
                        messages = shown.messages,
                        running = shown.running,
                        problem = problems[chat.id],
                        onQuote = { state.write(quoted(state.draft.text, it)) },
                        onAgain = { app.replies.again(chat, info, instead = shown.messages.lastOrNull()?.takeIf { !it.fromUser }?.id) },
                    )
                }
            }
            Composer(
                state = state,
                app = app,
                info = info,
                messages = shown?.messages.orEmpty(),
                isRunning = isRunning,
                onSend = ::send,
                onStop = { app.replies.stop(chat.id) },
            )
        }
    }

    if (choosesModel) {
        ModelSheet(app, chat.model?.let { model -> chat.providerId?.let { Pick(it, model) } }, onDismiss = { choosesModel = false }, onAddServer) { pick ->
            choosesModel = false
            change(chat.copy(providerId = pick.provider, model = pick.model))
            app.attempt { app.store.saveSetting(LAST_MODEL, "$pick") }
        }
    }
    if (showsSettings) {
        ChatSettings(app, chat, info, onDismiss = { showsSettings = false }, onChange = ::change)
    }
}

/** Null until the messages are there. */
@Composable
private fun shownMessages(app: LmChat, chat: Long): Shown? {
    var shown by remember(chat) { mutableStateOf<Shown?>(null) }
    LaunchedEffect(chat) {
        var version = -1
        combine(app.store.changes, app.replies.running) { changes, running -> changes to running[chat] }.conflate().collect { (changes, running) ->
            try {
                val messages = shown?.messages.takeIf { changes == version } ?: app.store.messages(chat)
                version = changes
                shown = Shown(messages, running)
            } catch (_: Problem) {
                // It is being locked.
            }
            // Replies can arrive faster than anyone reads.
            delay(60)
        }
    }
    return shown
}

internal fun titleOf(text: String): String {
    val line = text.lineSequence().map(String::trim).firstOrNull { it.isNotEmpty() } ?: return "Picture"
    return if (line.length <= 40) line else line.take(40).trimEnd() + "..."
}

internal fun quoted(draft: String, text: String): String {
    val quote = text.trim().lines().joinToString("\n") { "> $it" }
    return (if (draft.isBlank()) "" else draft.trimEnd() + "\n\n") + quote + "\n\n"
}

@Composable
private fun Welcome(hasServer: Boolean?, onAddServer: () -> Unit) = Column(
    Modifier.fillMaxSize().padding(32.dp),
    horizontalAlignment = Alignment.CenterHorizontally,
    verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
) {
    // While it is not known yet, nothing flashes up.
    if (hasServer == true) {
        Text("What would you like to know?", style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
    } else if (hasServer == false) {
        Text("Add a server to start", style = MaterialTheme.typography.titleMedium)
        Text(
            "LM Chat works with LM Studio or Ollama on your computer, and with online services such as OpenAI.",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
        Button(onClick = onAddServer) { Text("Add a server") }
    }
}

@Composable
private fun Composer(
    state: ChatState,
    app: LmChat,
    info: ModelInfo?,
    messages: List<Message>,
    isRunning: Boolean,
    onSend: () -> Unit,
    onStop: () -> Unit,
) = Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
    val context = LocalContext.current
    val picker = rememberLauncherForActivityResult(PickMultipleVisualMedia(MAX_PICTURES)) { picked ->
        for (uri in picked.take(MAX_PICTURES - state.pictures.size)) app.attempt { state.pictures += Pictures.load(context, uri) }
    }
    Column(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (state.pictures.isNotEmpty()) {
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (picture in state.pictures.toList()) {
                    Box {
                        Picture(picture, Modifier.size(72.dp))
                        Surface(onClick = { state.pictures -= picture }, Modifier.align(Alignment.TopEnd).size(28.dp), shape = RoundedCornerShape(14.dp)) {
                            Icon(Icons.Close, contentDescription = "Remove picture", Modifier.padding(5.dp))
                        }
                    }
                }
            }
            if (info?.seesImages == false) Hint("This model can't look at pictures. It is only told that there is one.")
        }
        ContextLine(state, info, messages)
        Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            IconAction(Icons.Picture, "Add pictures", enabled = state.pictures.size < MAX_PICTURES) {
                app.autoLock.expectReturn()
                picker.launch(PickVisualMediaRequest(ImageOnly))
            }
            OutlinedTextField(
                value = state.draft,
                onValueChange = { state.draft = it },
                modifier = Modifier.weight(1f),
                placeholder = { Text("Message") },
                maxLines = 6,
                shape = RoundedCornerShape(24.dp),
            )
            if (isRunning) {
                FilledIconButton(onClick = onStop, Modifier.size(48.dp)) { Icon(Icons.Stop, contentDescription = "Stop") }
            } else {
                FilledIconButton(onClick = onSend, Modifier.size(48.dp), enabled = state.draft.text.isNotBlank() || state.pictures.isNotEmpty()) {
                    Icon(Icons.Send, contentDescription = "Send")
                }
            }
        }
    }
}

@Composable
private fun Hint(text: String) = Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

/** How full the chat is, which matters most for models at home. */
@Composable
private fun ContextLine(state: ChatState, info: ModelInfo?, messages: List<Message>) {
    val chat = state.chat
    val model = chat.model ?: return
    if (messages.isEmpty()) return
    val size = chat.contextSize ?: ContextWindow.sizeFor(model, info?.contextSize)
    val saved = remember(messages, chat.prompt) { messages.sumOf(Replies::tokensOf) + ContextWindow.estimateTokens(chat.prompt) }
    val isCut = remember(messages, chat.prompt, size) { Replies.fitting(messages, chat.prompt, size).size < messages.size }
    val used = saved + ContextWindow.estimateTokens(state.draft.text) + state.pictures.size * ContextWindow.TOKENS_PER_IMAGE
    Hint(
        if (isCut) "This chat is longer than the model's context (${shortSize(size)}). The oldest messages are no longer sent."
        else "About ${(used * 100L / size).coerceIn(1, 100)}% of ${shortSize(size)} context used",
    )
}

/** A picture as it is in the store or about to be sent. It is made smaller to save memory. */
@Composable
fun Picture(file: ByteArray, modifier: Modifier = Modifier) {
    val picture by produceState<ImageBitmap?>(null, file) { value = Pictures.preview(file) }
    Surface(modifier, shape = RoundedCornerShape(10.dp), color = MaterialTheme.colorScheme.surfaceVariant) {
        picture?.let { Image(it, contentDescription = "Picture", Modifier.fillMaxSize().clip(RoundedCornerShape(10.dp)), contentScale = ContentScale.Crop) }
    }
}
