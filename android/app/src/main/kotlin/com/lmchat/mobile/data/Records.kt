package com.lmchat.mobile.data

import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.Base64
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

// The records that backups and syncing consist of. Each one is a JSON object with its type in "t", after its
// length in four bytes. The desktop app has them in exchange.rs, where all types and their fields are listed.

/** Goes up when older versions could no longer read the records. */
const val RECORDS_VERSION = 1

const val UNREADABLE = "The data could not be read."

/** The type of a record that was skipped */
const val TOO_LARGE = "too_large"

fun record(type: String, vararg values: Pair<String, Any?>) = JSONObject().put("t", type).apply {
    for ((name, value) in values) put(name, value ?: JSONObject.NULL)
}

class RecordWriter(out: OutputStream) {
    private val out = DataOutputStream(out)

    fun put(record: JSONObject) {
        val json = record.toString().toByteArray()
        out.writeInt(json.size)
        out.write(json)
    }

    fun flush() = out.flush()
}

class RecordReader(input: InputStream) {
    private val input = DataInputStream(input)

    /** Null at the end. */
    fun next(): JSONObject? {
        val first = input.read()
        if (first < 0) return null
        val length = (first shl 24) or (input.readUnsignedByte() shl 16) or input.readUnsignedShort()
        if (length < 0 || length > LARGEST) throw Problem(UNREADABLE)
        if (length > LARGEST_HERE) {
            var left = length.toLong()
            val buffer = ByteArray(1 shl 16)
            while (left > 0) {
                input.readFully(buffer, 0, minOf(left, buffer.size.toLong()).toInt())
                left -= minOf(left, buffer.size.toLong())
            }
            return record(TOO_LARGE)
        }
        val json = ByteArray(length).also(input::readFully)
        return try {
            JSONObject(String(json)).also { it.getString("t") }
        } catch (_: JSONException) {
            throw Problem(UNREADABLE)
        }
    }

    private companion object {
        /** As in the desktop app */
        const val LARGEST = 256 * 1024 * 1024

        /** A phone doesn't have the memory for more. A message with a few photos is far below this. */
        const val LARGEST_HERE = 32 * 1024 * 1024
    }
}

fun JSONObject.textOrNull(name: String): String? = if (isNull(name)) null else getString(name)
fun JSONObject.numberOrNull(name: String): Long? = if (isNull(name)) null else getLong(name)

fun JSONArray.texts(): List<String> = List(length(), ::getString)

/** For lists of an id and a time */
fun JSONArray.times(): Map<String, Long> = (0 until length()).associate { i -> getJSONArray(i).let { it.getString(0) to it.getLong(1) } }

fun isUid(text: String) = text.length == 32 && text.all { it in '0'..'9' || it in 'a'..'f' }

/** What was new, or what is in a backup */
data class Counts(
    val chats: Int = 0,
    val messages: Int = 0,
    val translations: Int = 0,
    val assistants: Int = 0,
    val servers: Int = 0,
    /** Chats, translations and assistants that were deleted */
    val deleted: Int = 0,
    /** What could not be decrypted or was too large */
    val unreadable: Int = 0,
) {
    operator fun plus(other: Counts) = Counts(
        chats + other.chats,
        messages + other.messages,
        translations + other.translations,
        assistants + other.assistants,
        servers + other.servers,
        deleted + other.deleted,
        unreadable + other.unreadable,
    )

    /** As in "2 chats, 1 message". Empty if there is nothing. */
    fun inWords(): String = listOf(
        chats to "chat",
        messages to "message",
        translations to "translation",
        assistants to "assistant",
        servers to "server",
    ).filter { it.first > 0 }.map { (count, name) -> if (count == 1) "1 $name" else "%,d %ss".format(count, name) }
        .plus(if (deleted > 0) listOf("$deleted deleted") else emptyList())
        .joinToString()

    companion object {
        fun from(report: JSONObject) = Counts(
            report.optInt("chats"),
            report.optInt("messages"),
            report.optInt("translations"),
            report.optInt("personas"),
            report.optInt("servers"),
            report.optInt("deleted"),
            report.optInt("unreadable"),
        )
    }
}

/**
 * The desktop app keeps pictures in the text of a message, as `![image 1](data:image/png;base64,...)`.
 * The phone keeps them on their own.
 */
object PicturesInText {
    private const val START = "![image "
    private const val ADDRESS = "](data:image/"

    /** The text without its pictures, and the pictures. */
    fun split(message: String): Pair<String, List<ByteArray>> {
        val text = StringBuilder()
        val pictures = mutableListOf<ByteArray>()
        var at = 0
        while (true) {
            val start = message.indexOf(START, at)
            if (start < 0) break
            val end = end(message, start)
            val picture = if (end > 0) decode(message, start, end) else null
            if (picture == null) {
                text.append(message, at, start + START.length)
                at = start + START.length
            } else {
                text.append(message, at, start)
                pictures += picture
                at = end + 1
            }
        }
        text.append(message, at, message.length)
        return (if (pictures.isEmpty()) message else text.trim().toString()) to pictures
    }

    /** Where the closing bracket is, or -1 if this is no picture. */
    private fun end(message: String, start: Int): Int {
        var at = start + START.length
        while (at < message.length && message[at] in '0'..'9') at++
        return if (message.startsWith(ADDRESS, at)) message.indexOf(')', at) else -1
    }

    private fun decode(message: String, start: Int, end: Int): ByteArray? {
        val comma = message.indexOf(',', start)
        if (comma !in start..end || !message.startsWith(";base64", comma - ";base64".length)) return null
        return try {
            Base64.getDecoder().decode(message.substring(comma + 1, end))
        } catch (_: IllegalArgumentException) {
            null
        }
    }

    fun join(text: String, pictures: List<ByteArray>): String {
        val addresses = pictures.mapIndexed { i, picture -> "![image ${i + 1}](${address(picture)})" }.joinToString("\n")
        return listOf(text, addresses).filter { it.isNotEmpty() }.joinToString("\n\n")
    }

    /** The picture as an address, which is also how servers want it. */
    fun address(picture: ByteArray) = "data:image/${type(picture)};base64," + Base64.getEncoder().encodeToString(picture)

    /** Pictures from this phone are always JPEG, others can be something else. */
    private fun type(picture: ByteArray): String {
        val start = String(picture, 0, minOf(picture.size, 12), Charsets.ISO_8859_1)
        return when {
            start.startsWith("\u0089PNG") -> "png"
            start.startsWith("GIF8") -> "gif"
            start.startsWith("RIFF") && start.endsWith("WEBP") -> "webp"
            else -> "jpeg"
        }
    }
}

/** For streams that end too early or can't be used. */
fun IOException.inWords(): String = message?.takeIf { it.isNotBlank() } ?: "it ended too early"
