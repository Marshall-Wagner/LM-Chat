package com.lmchat.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.LmChat
import com.lmchat.mobile.chat.BUILT_IN_ASSISTANTS
import com.lmchat.mobile.chat.ContextWindow
import com.lmchat.mobile.data.Chat
import com.lmchat.mobile.net.ModelInfo
import java.util.Locale
import kotlin.math.roundToInt

/** Below this, not even a short question and its answer fit. */
private const val SMALLEST_CONTEXT = 2048

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatSettings(app: LmChat, chat: Chat, info: ModelInfo?, onDismiss: () -> Unit, onChange: (Chat) -> Unit) {
    val own by saved(app, emptyList()) { assistants() }
    var prompt by remember { mutableStateOf(chat.prompt) }
    var temperature by remember { mutableFloatStateOf(chat.temperature.toFloat()) }
    var size by remember { mutableStateOf(chat.contextSize?.toString().orEmpty()) }

    val chosenSize = size.toIntOrNull()
    val sizeIsWrong = size.isNotEmpty() && (chosenSize == null || chosenSize < SMALLEST_CONTEXT)

    fun close() {
        val changed = chat.copy(
            prompt = prompt.trim(),
            temperature = (temperature * 10).roundToInt() / 10.0,
            contextSize = if (sizeIsWrong) chat.contextSize else chosenSize,
        )
        if (changed != chat) onChange(changed)
        onDismiss()
    }

    ModalBottomSheet(onDismissRequest = ::close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            val assistants = BUILT_IN_ASSISTANTS + own.map { it.name to it.prompt }
            val current = assistants.firstOrNull { it.second.trim() == prompt.trim() } ?: ("Own instructions" to prompt)
            Text("Assistant", style = MaterialTheme.typography.titleSmall)
            Choice(current, assistants, { it.first }) { prompt = it.second }
            OutlinedTextField(
                value = prompt,
                onValueChange = { prompt = it },
                modifier = Modifier.fillMaxWidth(),
                label = { Text("Instructions for the model") },
                supportingText = { Text("They are sent along with every message of this chat.") },
                minLines = 3,
                maxLines = 8,
            )
            Text(String.format(Locale.US, "Temperature: %.1f", temperature), style = MaterialTheme.typography.titleSmall)
            Slider(temperature, { temperature = it }, Modifier.semantics { contentDescription = "Temperature" }, valueRange = 0f..2f, steps = 19)
            Text("Low values give predictable replies, high values more varied ones.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            val found = ContextWindow.sizeFor(chat.model.orEmpty(), info?.contextSize)
            OutlinedTextField(
                value = size,
                onValueChange = { size = it.filter(Char::isDigit).take(8) },
                modifier = Modifier.fillMaxWidth(),
                label = { Text("Context size in tokens") },
                placeholder = { Text("$found") },
                supportingText = {
                    Text(
                        if (sizeIsWrong) "It has to be at least $SMALLEST_CONTEXT."
                        else if (info?.contextSize != null) "If this is empty, LM Chat uses what the server reports: $found."
                        else "The server doesn't report a size. If this is empty, LM Chat assumes $found.",
                    )
                },
                isError = sizeIsWrong,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                singleLine = true,
            )
        }
    }
}
