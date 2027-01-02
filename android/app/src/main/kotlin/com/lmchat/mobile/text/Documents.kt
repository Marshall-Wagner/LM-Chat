package com.lmchat.mobile.text

/** A file that was attached in the desktop app */
class Document(val name: String, /** Like "pages 1-5 of 12" */ val pages: String, val text: String)

private val START = Regex("<document name=\"([^\"\n]*)\" (page|slide|sheet|part)s=\"([^\"\n]*)\">\n")
private const val END = "\n</document>"

/**
 * The text of attached files is part of the message. Here it is taken out, so that the rest can be shown without it.
 * The desktop app writes it, in documents.ts.
 */
fun splitDocuments(message: String): Pair<List<Document>, String> {
    val documents = mutableListOf<Document>()
    val rest = StringBuilder()
    var at = 0
    while (true) {
        val start = START.find(message, at) ?: break
        // Starts one earlier, in case there is no text at all
        val end = message.indexOf(END, start.range.last)
        if (end < 0) break
        val (name, unit, pages) = start.destructured
        val isOne = pages.substringBefore(" of ").all(Char::isDigit)
        documents += Document(name, if (pages == "1 of 1") "1 $unit" else "$unit${if (isOne) "" else "s"} $pages", message.substring(minOf(start.range.last + 1, end), end))
        rest.append(message, at, start.range.first)
        at = end + END.length
    }
    return documents to rest.append(message, at, message.length).toString().trim()
}
