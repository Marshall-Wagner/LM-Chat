package com.lmchat.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import com.lmchat.mobile.text.Align
import com.lmchat.mobile.text.Block
import com.lmchat.mobile.text.Span
import com.lmchat.mobile.text.splitBlocks
import com.lmchat.mobile.text.splitSpans

/** Quotes and lists inside each other. Past this the text is shown as it is. */
private const val MAX_DEPTH = 8

/** The reply of a model with its formatting. */
@Composable
fun MarkdownText(text: String, modifier: Modifier = Modifier, depth: Int = 0) {
    if (depth > MAX_DEPTH) return Text(text, modifier)
    val blocks = remember(text) { splitBlocks(text) }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(if (depth == 0) 10.dp else 6.dp)) {
        for (block in blocks) BlockView(block, depth)
    }
}

@Composable
private fun BlockView(block: Block, depth: Int) = when (block) {
    is Block.Text -> Inline(block.text)
    is Block.Code -> CodeView(block)
    is Block.Heading -> {
        val style = with(MaterialTheme.typography) { listOf(headlineSmall, titleLarge, titleMedium) }.getOrElse(block.level - 1) { MaterialTheme.typography.titleSmall }
        Inline(block.text, Modifier.semantics { heading() }, style = style.copy(fontWeight = FontWeight.SemiBold))
    }
    Block.Rule -> HorizontalDivider()
    is Block.Quote -> Row(Modifier.height(IntrinsicSize.Min)) {
        Box(Modifier.width(3.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outline))
        MarkdownText(block.text, Modifier.padding(start = 10.dp), depth + 1)
    }
    is Block.Items -> Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        block.items.forEachIndexed { i, item ->
            val mark = when {
                item.done != null -> if (item.done) "\u2611" else "\u2610"
                block.start != null -> "${block.start + i}."
                else -> "\u2022"
            }
            Row {
                Text(mark, Modifier.width(if (block.start == null) 20.dp else 30.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
                MarkdownText(item.text, Modifier.weight(1f), depth + 1)
            }
        }
    }
    is Block.Table -> TableView(block)
}

@Composable
private fun CodeView(block: Block.Code) {
    val context = LocalContext.current
    val shape = RoundedCornerShape(8.dp)
    Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainerLowest, shape).border(1.dp, MaterialTheme.colorScheme.outlineVariant, shape)) {
        Row(Modifier.fillMaxWidth().padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(block.language, Modifier.weight(1f), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            SmallAction("Copy code") { context.copyText(block.text) }
        }
        Text(
            block.text,
            Modifier.horizontalScroll(rememberScrollState()).padding(start = 12.dp, end = 12.dp, bottom = 12.dp),
            fontFamily = FontFamily.Monospace,
            style = MaterialTheme.typography.bodySmall,
            softWrap = false,
        )
    }
}

@Composable
private fun TableView(table: Block.Table) {
    // Models sometimes write rows that are longer or shorter than the first one.
    val columns = maxOf(table.head.size, table.rows.maxOfOrNull { it.size } ?: 0)
    val line = MaterialTheme.colorScheme.outlineVariant
    val headColor = MaterialTheme.colorScheme.surfaceVariant
    Box(Modifier.horizontalScroll(rememberScrollState()).border(1.dp, line)) {
        Layout(content = {
            for ((i, row) in (listOf(table.head) + table.rows).withIndex()) {
                for (column in 0 until columns) {
                    val align = when (table.align.getOrNull(column)) {
                        Align.CENTER -> TextAlign.Center
                        Align.END -> TextAlign.End
                        else -> TextAlign.Start
                    }
                    Box(Modifier.background(if (i == 0) headColor else Color.Transparent).border(0.5.dp, line).padding(horizontal = 10.dp, vertical = 6.dp)) {
                        val style = MaterialTheme.typography.bodyMedium.copy(textAlign = align, fontWeight = if (i == 0) FontWeight.SemiBold else null)
                        Inline(row.getOrElse(column) { "" }, Modifier.fillMaxWidth(), style)
                    }
                }
            }
        }) { cells, _ ->
            val widest = 260.dp.roundToPx()
            val widths = List(columns) { column -> cells.filterIndexed { i, _ -> i % columns == column }.maxOf { it.maxIntrinsicWidth(Constraints.Infinity) }.coerceAtMost(widest) }
            val rows = cells.chunked(columns)
            val heights = rows.map { row -> row.withIndex().maxOf { (i, cell) -> cell.minIntrinsicHeight(widths[i]) } }
            val placed = rows.mapIndexed { r, row -> row.mapIndexed { i, cell -> cell.measure(Constraints.fixed(widths[i], heights[r])) } }
            layout(widths.sum(), heights.sum()) {
                var y = 0
                placed.forEachIndexed { r, row ->
                    var x = 0
                    row.forEachIndexed { i, cell ->
                        cell.place(x, y)
                        x += widths[i]
                    }
                    y += heights[r]
                }
            }
        }
    }
}

@Composable
private fun Inline(text: String, modifier: Modifier = Modifier, style: androidx.compose.ui.text.TextStyle = LocalTextStyle.current) {
    val context = LocalContext.current
    val code = SpanStyle(fontFamily = FontFamily.Monospace, background = MaterialTheme.colorScheme.surfaceVariant)
    val link = SpanStyle(color = MaterialTheme.colorScheme.primary, textDecoration = TextDecoration.Underline)
    val shown = remember(text, code, link) {
        buildAnnotatedString { append(splitSpans(text), code, link) { context.openLink(it) } }
    }
    Text(shown, modifier, style = style)
}

private fun AnnotatedString.Builder.append(spans: List<Span>, code: SpanStyle, link: SpanStyle, open: (String) -> Unit) {
    fun inside(inner: List<Span>) = append(inner, code, link, open)
    for (span in spans) {
        when (span) {
            is Span.Text -> append(span.text)
            is Span.Code -> withStyle(code) { append(span.text) }
            is Span.Bold -> withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { inside(span.spans) }
            is Span.Italic -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { inside(span.spans) }
            is Span.Struck -> withStyle(SpanStyle(textDecoration = TextDecoration.LineThrough)) { inside(span.spans) }
            is Span.Link -> withLink(LinkAnnotation.Clickable(span.address, TextLinkStyles(link)) { open(span.address) }) { inside(span.spans) }
        }
    }
}
