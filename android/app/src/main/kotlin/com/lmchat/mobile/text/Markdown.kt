package com.lmchat.mobile.text

import java.net.URI
import java.net.URISyntaxException
import java.util.regex.Matcher
import java.util.regex.Pattern

// Splits the reply of a model into parts that are shown differently. This follows the desktop
// app, so that a reply looks the same in both.

sealed interface Block {
    data class Text(val text: String) : Block
    data class Quote(val text: String) : Block
    data class Code(val text: String, val language: String) : Block
    data class Heading(val text: String, val level: Int) : Block
    data object Rule : Block
    data class Items(val start: Int?, val items: List<Item>) : Block
    data class Table(val head: List<String>, val rows: List<List<String>>, val align: List<Align>) : Block
}

/** `done` is set for items with a box to tick. */
data class Item(val text: String, val done: Boolean? = null)

enum class Align { START, CENTER, END }

private class Found(val block: Block, val next: Int)

fun splitBlocks(content: String): List<Block> {
    val lines = content.lines()
    val blocks = mutableListOf<Block>()
    val text = mutableListOf<String>()
    fun endText() {
        // There is space around blocks anyway, so empty lines there are left out.
        while (text.isNotEmpty() && text.last().isBlank()) text.removeAt(text.lastIndex)
        if (text.isNotEmpty()) blocks += Block.Text(text.joinToString("\n"))
        text.clear()
    }
    var at = 0
    while (at < lines.size) {
        val found = readCode(lines, at) ?: readQuote(lines, at) ?: readTable(lines, at) ?: readHeading(lines, at) ?: readRule(lines, at) ?: readItems(lines, at)
        if (found == null) {
            text += lines[at++]
            continue
        }
        endText()
        blocks += found.block
        at = found.next
        while (at < lines.size && lines[at].isBlank()) at++
    }
    endText()
    return blocks
}

private val FENCE = Regex("""^\s*(`{3,}|~{3,})([^`]*)$""")
private val FENCE_END = Regex("^(?:`+|~+)$")

/** The line that ends a code block, or the number of lines if nothing does. */
private fun endOfCode(lines: List<String>, at: Int, mark: String): Int {
    for (i in at + 1 until lines.size) {
        val line = lines[i].trim()
        if (line.startsWith(mark) && FENCE_END.matches(line)) return i
    }
    return lines.size
}

/** The first line after a code block. If it has no end (yet), only its first line counts. */
private fun afterCode(lines: List<String>, at: Int, mark: String): Int {
    val end = endOfCode(lines, at, mark)
    return if (end < lines.size) end + 1 else at + 1
}

private fun readCode(lines: List<String>, at: Int): Found? {
    val (mark, language) = FENCE.find(lines[at])?.destructured ?: return null
    val end = endOfCode(lines, at, mark)
    val code = outdentCode(lines.subList(at + 1, end), indentOf(lines[at]))
    return Found(Block.Code(code.joinToString("\n"), language.trim()), end + 1)
}

private val QUOTE = Regex("^>(?: |$)")

private fun readQuote(lines: List<String>, at: Int): Found? {
    var next = at
    while (next < lines.size && QUOTE.containsMatchIn(lines[next])) next++
    if (next == at) return null
    val text = lines.subList(at, next).joinToString("\n") { it.drop(1).removePrefix(" ") }.trimEnd()
    return Found(Block.Quote(text), next)
}

private val HEADING = Regex("""^ {0,3}(#{1,6})[ \t]+(.+)$""")

private fun readHeading(lines: List<String>, at: Int): Found? {
    val (marks, rest) = HEADING.find(lines[at])?.destructured ?: return null
    val text = rest.trim().replace(Regex("""[ \t]#+$"""), "").trim()
    return if (text.isEmpty()) null else Found(Block.Heading(text, marks.length), at + 1)
}

private val RULE = Regex("""^([-*_])(?:\1{2,}|(?: \1){2,})$""")

private fun readRule(lines: List<String>, at: Int): Found? = if (RULE.matches(lines[at].trim())) Found(Block.Rule, at + 1) else null

private val ITEM = Regex("""^([ \t]*)([-*+]|\d{1,9}[.)])(?:([ \t]+)(.*))?$""")
private val BOX = Regex("""^\[([ xX])][ \t]+""")

private fun readItems(lines: List<String>, at: Int): Found? {
    val base = indentOf(lines[at])
    val number = ITEM.find(lines[at])?.groupValues?.get(2)?.dropLast(1)?.toIntOrNull()
    // Models indent by 2, 3 or 4 spaces, whatever the length of the number or dash.
    fun isInside(line: String) = indentOf(line) >= base + 2
    val items = mutableListOf<Item>()
    var next = at
    var i = at
    while (i < lines.size) {
        val match = ITEM.find(lines[i])
        if (match == null || RULE.matches(lines[i].trim()) || isInside(lines[i])) break
        val (_, mark, space, first) = match.destructured
        if (mark[0].isDigit() != (number != null)) break

        // Everything below that belongs to the item, and how far all of it is indented.
        var indent = base + mark.length + space.length.coerceIn(1, 4)
        var end = FENCE.find(first)?.let { afterCode(lines, i, it.groupValues[1]) } ?: (i + 1)
        while (end < lines.size) {
            var line = end
            while (line < lines.size && lines[line].isBlank()) line++
            if (line == lines.size || !isInside(lines[line])) break
            indent = minOf(indent, indentOf(lines[line]))
            end = FENCE.find(lines[line])?.let { afterCode(lines, line, it.groupValues[1]) } ?: (line + 1)
        }

        val text = outdentAll(listOf(first) + lines.subList(i + 1, end), indent).joinToString("\n")
        val box = BOX.find(text)
        items += if (box == null) Item(text) else Item(text.drop(box.value.length), done = box.groupValues[1] != " ")
        next = end
        i = end
        while (i < lines.size && lines[i].isBlank()) i++
    }
    return if (items.isEmpty()) null else Found(Block.Items(number, items), next)
}

private fun leadingSpace(line: String) = line.takeWhile { it.isWhitespace() }.replace("\t", "    ")
private fun indentOf(line: String) = leadingSpace(line).length
private fun outdent(line: String, by: Int) = if (by > 0) leadingSpace(line).drop(by) + line.trimStart() else line

/** Takes the same away from every line, because in code the difference between them matters. */
private fun outdentCode(code: List<String>, by: Int): List<String> {
    val same = code.filter { it.isNotBlank() }.minOfOrNull(::indentOf)?.coerceAtMost(by) ?: by
    return code.map { outdent(it, same) }
}

private fun outdentAll(lines: List<String>, by: Int): List<String> = buildList {
    var i = 0
    while (i < lines.size) {
        add(outdent(lines[i], by))
        val end = FENCE.find(lines[i])?.let { afterCode(lines, i, it.groupValues[1]) - 1 } ?: i
        if (end > i) {
            addAll(outdentCode(lines.subList(i + 1, end), by))
            add(outdent(lines[end], by))
            i = end
        }
        i++
    }
}

private fun readTable(lines: List<String>, at: Int): Found? {
    if ('|' !in lines[at] || !isDivider(lines.getOrNull(at + 1).orEmpty())) return null
    val align = splitRow(lines[at + 1]).map {
        when {
            !it.endsWith(":") -> Align.START
            it.startsWith(":") -> Align.CENTER
            else -> Align.END
        }
    }
    var next = at + 2
    while (next < lines.size && '|' in lines[next]) next++
    return Found(Block.Table(splitRow(lines[at]), lines.subList(at + 2, next).map(::splitRow), align), next)
}

private val DIVIDER_CELL = Regex("^:?-+:?$")

/** The line below the first row of a table, such as |---|:-:|. */
private fun isDivider(line: String) = '|' in line && splitRow(line).all(DIVIDER_CELL::matches)

private val CELL_PART = Regex("""\\\||(?<!`)(`+)(?!`).*?(?<!`)\1(?!`)|[^|\\`]+|[\s\S]""")

/** The cells of a table row. A | after a backslash or inside `code` belongs to the text. */
private fun splitRow(line: String): List<String> {
    val cells = mutableListOf(StringBuilder())
    for (part in CELL_PART.findAll(line.trim().removePrefix("|"))) {
        if (part.value == "|") cells += StringBuilder() else cells.last().append(part.value.replace("\\|", "|"))
    }
    if (cells.size > 1 && cells.last().isBlank()) cells.removeAt(cells.lastIndex) // after the last |
    return cells.map { it.trim().toString() }
}

/** A piece of a line. */
sealed interface Span {
    data class Text(val text: String) : Span
    data class Code(val text: String) : Span
    data class Bold(val spans: List<Span>) : Span
    data class Italic(val spans: List<Span>) : Span
    data class Struck(val spans: List<Span>) : Span
    data class Link(val address: String, val spans: List<Span>) : Span
}

// Stars and underscores also turn up in file names, sums and code, so they only count at the
// edges of words, and not in src/*.ts or src/**/a.ts.
private val INLINE: Pattern = Pattern.compile(
    listOf(
        """(?<![`\\])(?<ticks>`+)(?!`)(?<code>.{1,1000}?)(?<!`)\k<ticks>(?!`)""",
        """(?<![\w:\\])\\(?<escaped>[*_#`~|$>])""", // not in C:\_folder
        // Not with invisible characters, which can make an address look like another one.
        """!?\[(?<label>(?:[^\[\]\n]++|\[[^\[\]\n]*+])*+)]\((?<address>(?:https?://|mailto:)[^\s()\u200b-\u206f]++(?:\([^\s()\u200b-\u206f]*+\)[^\s()\u200b-\u206f]*+)*+)(?: "[^"\n]*")?\)""",
        """(?<![\w*\\])\*\*(?![\s/])(?<bold>.{1,1000}?)(?<!\s)\*\*(?![*\d])""",
        """(?<![\w\\])__(?!\s|[a-z\d_]+__|[A-Z\d_]+__)(?<bold2>.{1,1000}?)(?<!\s)__(?!\w)""", // not __init__
        """(?<![~\\])~~(?![\s~])(?<struck>.{1,1000}?)(?<!\s)~~(?!~)""",
        """(?<![\w*\\])\*(?![\s*./])(?<italic>[^*\n]+)(?<!\s)\*(?![\w*])""",
        """(?<![\w\\])_(?![\s_])(?<italic2>[^_\n]+)(?<!\s)_(?!\w)""",
        """(?<url>https?://[!#-)+-;=?-Z\[\\\]\^_a-~]+)""", // up to a space, a quotation mark, * or a letter such as é
        """<[bB][rR] ?/?>""",
    ).joinToString("|"),
)

/** With `links` off, addresses are only text. A link can't have another one inside. */
fun splitSpans(text: String, links: Boolean = true): List<Span> = buildList {
    val match = INLINE.matcher(text)
    var end = 0
    while (match.find()) {
        if (match.start() > end) add(Span.Text(text.substring(end, match.start())))
        end = match.end()
        addAll(styled(match, links))
    }
    if (end < text.length) add(Span.Text(text.substring(end)))
}

private fun styled(match: Matcher, links: Boolean): List<Span> {
    fun inside(vararg names: String) = names.firstNotNullOfOrNull { match.group(it) }
    inside("code")?.let { code ->
        val padded = code.length > 2 && code.startsWith(' ') && code.endsWith(' ') && code.isNotBlank()
        return listOf(Span.Code(if (padded) code.substring(1, code.length - 1) else code))
    }
    inside("bold", "bold2")?.let { return listOf(Span.Bold(splitSpans(it, links))) }
    inside("italic", "italic2")?.let { return listOf(Span.Italic(splitSpans(it, links))) }
    inside("struck")?.let { return listOf(Span.Struck(splitSpans(it, links))) }
    inside("address")?.let { address ->
        // The address is always visible, because the name can claim anything.
        val label = inside("label").orEmpty()
        val shown = if (label.isEmpty() || label == address) listOf(Span.Text(address)) else splitSpans(label, links = false) + Span.Text(" ($address)")
        return if (links && isWebAddress(address)) listOf(Span.Link(address, shown)) else shown
    }
    inside("url")?.let { url ->
        val address = url.take(endOfAddress(url))
        if (!links || !isWebAddress(address)) return listOf(Span.Text(url))
        return listOfNotNull(Span.Link(address, listOf(Span.Text(address))), url.drop(address.length).takeIf { it.isNotEmpty() }?.let(Span::Text))
    }
    inside("escaped")?.let { return listOf(Span.Text(it)) }
    return listOf(Span.Text(if (match.group().startsWith("<")) "\n" else match.group()))
}

/** Whether this leads to a website, and to the one it seems to: a@b.example is b.example. */
fun isWebAddress(address: String): Boolean = try {
    val uri = URI(address)
    (uri.scheme.equals("http", ignoreCase = true) || uri.scheme.equals("https", ignoreCase = true)) && !uri.host.isNullOrEmpty() && uri.rawUserInfo == null
} catch (_: URISyntaxException) {
    false
}

/** The length of the address at the start of a text, without what belongs to the sentence: "(see https://a.b)." */
fun endOfAddress(text: String): Int {
    var round = 0
    var square = 0
    var end = 0
    while (end < text.length) {
        when (text[end]) {
            '(' -> round++
            '[' -> square++
            ')' -> if (--round < 0) break
            ']' -> if (--square < 0) break
        }
        end++
    }
    while (end > 0 && text[end - 1] in ".,;:!?'|") end--
    return end
}

/** Some models write their thoughts into the reply before the actual text. */
fun withoutThoughts(text: String): String {
    val start = text.trimStart()
    if (!start.startsWith("<think>")) return text.trim()
    return start.substringAfter("</think>", "").trim()
}
