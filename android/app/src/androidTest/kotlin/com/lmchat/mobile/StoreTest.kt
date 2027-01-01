package com.lmchat.mobile

import androidx.test.platform.app.InstrumentationRegistry
import com.lmchat.mobile.data.Chat
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.data.Store
import com.lmchat.mobile.data.Vault
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test

private const val FIRST = "violet harbor clock sandwich"
private const val SECOND = "seven quiet trains at noon"

class StoreTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val file: File = context.getDatabasePath("test.db")
    private var store = Store(context, "test.db")
    private val picture = ByteArray(5000) { (it * 7).toByte() }

    /** Everything that must not be readable while encryption is on */
    private val secrets = listOf("Trip to Lisbon", "Which tram goes", "Number 28", "Answer like a local", "Home server", "10.1.2.3", "Travel guide", "Bom dia", "Good morning")

    @Before
    @After
    fun clean() {
        store.close()
        context.deleteDatabase("test.db")
        store = Store(context, "test.db")
    }

    private fun restart() {
        store.close()
        store = Store(context, "test.db")
    }

    private fun problem(work: suspend () -> Unit): String = runBlocking {
        try {
            work()
        } catch (e: Problem) {
            return@runBlocking e.message.orEmpty()
        }
        fail("there should be a problem")
        ""
    }

    private fun isInFile(text: ByteArray): Boolean {
        val parts = file.parentFile!!.listFiles { it -> it.name.startsWith("test.db") }!!
        // Latin-1 keeps every byte as one character.
        return parts.any { text.toString(Charsets.ISO_8859_1) in it.readBytes().toString(Charsets.ISO_8859_1) }
    }

    private suspend fun fill(): Long {
        val provider = store.saveProvider(null, "Home server", "http://10.1.2.3:1234", "sk-very-secret")
        store.saveAssistant(null, "Travel guide", "Answer like a local.")
        val chat = store.saveChat(Chat(title = "Trip to Lisbon", prompt = "Answer like a local.", providerId = provider, model = "some/model", temperature = 0.4, contextSize = 9000))
        store.addMessage(chat, fromUser = true, "Which tram goes to the castle?", listOf(picture))
        store.addMessage(chat, fromUser = false, "Number 28.", tokens = 4, speed = 20.5)
        store.addTranslation("", "English", "Bom dia", "Good morning")
        return chat
    }

    private suspend fun check(chat: Long) {
        val provider = store.providers().single()
        assertEquals(listOf("Home server", "http://10.1.2.3:1234", true), listOf(provider.name, provider.address, provider.hasKey))
        assertEquals("sk-very-secret", store.connection(provider.id).key)
        assertEquals("Travel guide" to "Answer like a local.", store.assistants().single().let { it.name to it.prompt })
        assertEquals(Chat(chat, "Trip to Lisbon", "Answer like a local.", provider.id, "some/model", 0.4, 9000), store.chats().single())
        val (question, answer) = store.messages(chat)
        assertEquals("Which tram goes to the castle?" to true, question.text to question.fromUser)
        assertArrayEquals(picture, store.image(question.images.single()))
        assertEquals(listOf("Number 28.", false, 4L, 20.5), listOf(answer.text, answer.fromUser, answer.tokens, answer.speed))
        assertEquals(listOf("", "English", "Bom dia", "Good morning"), store.translations().single().let { listOf(it.from, it.to, it.source, it.result) })
    }

    @Test
    fun withoutAPassphraseOnlyTheKeyIsProtected() = runBlocking {
        val chat = fill()
        restart()
        check(chat)
        assertEquals(Vault.OFF, store.vault.value)
        assertTrue(isInFile("Which tram goes".toByteArray()))
        assertTrue("the API key is never saved as plain text", !isInFile("sk-very-secret".toByteArray()))
    }

    @Test
    fun encryptionFromStartToEnd() = runBlocking {
        val chat = fill()
        assertTrue(problem { store.encrypt("too short") }.startsWith("The passphrase needs at least 15"))
        store.encrypt(FIRST)
        check(chat)
        for (secret in secrets + "sk-very-secret") assertTrue("$secret can be read in the file", !isInFile(secret.toByteArray()))
        assertTrue("the picture can be read in the file", !isInFile(picture.copyOf(64)))

        restart()
        store.open()
        assertEquals(Vault.LOCKED, store.vault.value)
        assertEquals("LM Chat is locked.", problem { store.chats() })
        assertEquals("LM Chat is locked.", problem { store.addMessage(chat, fromUser = true, "must not be saved as plain text") })
        assertEquals("This is not the right passphrase.", problem { store.unlock(SECOND) })
        assertEquals(Vault.LOCKED, store.vault.value)
        store.unlock(FIRST)
        check(chat)

        assertEquals("This is not the right passphrase.", problem { store.changePassphrase(SECOND, SECOND) })
        store.changePassphrase(FIRST, SECOND)
        check(chat)
        store.lock()
        assertEquals("LM Chat is locked.", problem { store.messages(chat) })
        assertEquals("This is not the right passphrase.", problem { store.unlock(FIRST) })
        store.unlock(SECOND)
        check(chat)

        assertEquals("This is not the right passphrase.", problem { store.stopEncrypting(FIRST) })
        store.stopEncrypting(SECOND)
        restart()
        check(chat)
        assertEquals(Vault.OFF, store.vault.value)
        assertTrue(!isInFile("sk-very-secret".toByteArray()))
    }

    @Test
    fun longMessagesCanBeReadAgain() = runBlocking {
        val long = "A long text with \u00e4 and \uD83D\uDE00. ".repeat(100_000)
        store.encrypt(FIRST)
        val chat = store.saveChat(Chat(title = "Long"))
        store.addMessage(chat, fromUser = true, long)
        assertEquals(long, store.messages(chat).single().text)
        store.changePassphrase(FIRST, SECOND)
        assertEquals(long, store.messages(chat).single().text)
    }

    @Test
    fun deletingAlsoRemovesWhatBelongsToIt() = runBlocking {
        val chat = fill()
        val image = store.messages(chat).first().images.single()
        store.deleteProvider(store.providers().single().id)
        assertEquals("chats outlive their server", 1, store.chats().size)
        assertTrue(problem { store.connection(1) }.startsWith("This server was removed"))
        store.deleteChat(chat)
        assertEquals(0, store.messages(chat).size)
        assertNull(store.image(image))
        assertTrue("deleted text is overwritten", !isInFile("Which tram goes".toByteArray()))
        assertEquals("This chat was deleted.", problem { store.addMessage(chat, fromUser = true, "too late") })
    }

    @Test
    fun aChangedKeyReplacesTheOldOne() = runBlocking {
        val id = store.saveProvider(null, "a", "https://a.example", "old")
        store.saveProvider(id, "b", "https://b.example", null)
        assertEquals("b" to "old", store.providers().single().name to store.connection(id).key)
        store.saveProvider(id, "b", "https://b.example", "")
        assertEquals(false to "", store.providers().single().hasKey to store.connection(id).key)
    }

    @Test
    fun aDamagedFileIsNotDeleted() = runBlocking {
        store.close()
        file.parentFile!!.mkdirs()
        file.writeText("This is not a database. ".repeat(500))
        restart()
        assertNotNull(problem { store.open() })
        assertTrue(file.readText().startsWith("This is not a database."))
    }
}
