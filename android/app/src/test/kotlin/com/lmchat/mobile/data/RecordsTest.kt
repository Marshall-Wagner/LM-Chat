package com.lmchat.mobile.data

import java.io.ByteArrayOutputStream
import java.io.DataOutputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class RecordsTest {
    @Test
    fun picturesLeaveTheText() {
        val (text, pictures) = PicturesInText.split("look ![image x] here\n\n![image 1](data:image/png;base64,AQID)\n![image 2](data:image/jpeg;base64,BAU=)")
        assertEquals("look ![image x] here", text)
        assertEquals(listOf(listOf<Byte>(1, 2, 3), listOf<Byte>(4, 5)), pictures.map { it.toList() })
        assertEquals("" to 1, PicturesInText.split("![image 1](data:image/png;base64,AQID)").let { it.first to it.second.size })
        // None of these is a picture, so nothing may change.
        for (other in listOf("", "  spaces stay \n", "![image 1](https://example.com/a.png)", "![image 1](data:image/png;base64,AQID", "![image 1](data:image/png;base64,%%)", "![image 1](data:image/svg+xml,<svg/>)", "![image ")) {
            assertEquals(other to emptyList<ByteArray>(), PicturesInText.split(other))
        }
    }

    @Test
    fun picturesComeBack() {
        val png = byteArrayOf(0x89.toByte(), 'P'.code.toByte(), 'N'.code.toByte(), 'G'.code.toByte(), 1, 2)
        val webp = "RIFF\u0001\u0002\u0003\u0004WEBPVP8 ".toByteArray(Charsets.ISO_8859_1)
        val joined = PicturesInText.join("Two pictures", listOf(png, webp))
        assertTrue(joined.startsWith("Two pictures\n\n![image 1](data:image/png;base64,") && "\n![image 2](data:image/webp;base64," in joined)
        val (text, pictures) = PicturesInText.split(joined)
        assertEquals("Two pictures", text)
        assertArrayEquals(png, pictures[0])
        assertArrayEquals(webp, pictures[1])
        assertEquals("Only text", PicturesInText.join("Only text", emptyList()))
        assertTrue(PicturesInText.join("", listOf(ByteArray(0))).startsWith("![image 1](data:image/jpeg;"))
    }

    @Test
    fun recordsOneAfterTheOther() {
        val out = ByteArrayOutputStream()
        RecordWriter(out).apply {
            put(record("chat", "title" to "Gr\u00fcn \uD83C\uDF3F / \"quoted\"", "server" to null, "temperature" to 1.0))
            put(record("done"))
        }
        val reader = RecordReader(out.toByteArray().inputStream())
        val chat = reader.next()!!
        assertEquals("Gr\u00fcn \uD83C\uDF3F / \"quoted\"", chat.getString("title"))
        assertNull(chat.textOrNull("server"))
        assertNull(chat.textOrNull("not there"))
        assertEquals("done", reader.next()!!.getString("t"))
        assertNull(reader.next())
    }

    @Test
    fun whatIsTooLargeIsSkipped() {
        val out = ByteArrayOutputStream()
        DataOutputStream(out).apply {
            writeInt(33 * 1024 * 1024)
            repeat(33) { write(ByteArray(1024 * 1024)) }
        }
        RecordWriter(out).put(record("done"))
        val reader = RecordReader(out.toByteArray().inputStream())
        assertEquals(listOf(TOO_LARGE, "done"), List(2) { reader.next()!!.getString("t") })
    }

    @Test
    fun nonsenseIsRefused() {
        for (bytes in listOf(byteArrayOf(0, 0, 0, 2, '{'.code.toByte(), 'x'.code.toByte()), byteArrayOf(0, 0, 0, 2, '{'.code.toByte(), '}'.code.toByte()), byteArrayOf(-1, -1, -1, -1), byteArrayOf(0x7f, 0, 0, 0))) {
            assertThrows(Problem::class.java) { RecordReader(bytes.inputStream()).next() }
        }
    }

    @Test
    fun countsInWords() {
        assertEquals("", Counts().inWords())
        assertEquals("1 chat, 2 messages, 1 deleted", Counts(chats = 1, messages = 2, deleted = 1).inWords())
    }
}
