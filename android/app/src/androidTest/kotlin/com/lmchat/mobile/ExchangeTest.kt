package com.lmchat.mobile

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.test.platform.app.InstrumentationRegistry
import com.lmchat.mobile.data.Backups
import com.lmchat.mobile.data.Chat
import com.lmchat.mobile.data.Counts
import com.lmchat.mobile.data.Exchange
import com.lmchat.mobile.data.PicturesInText
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.data.RecordReader
import com.lmchat.mobile.data.RecordWriter
import com.lmchat.mobile.data.Store
import com.lmchat.mobile.data.record
import com.lmchat.mobile.data.rows
import com.lmchat.mobile.sync.Heard
import com.lmchat.mobile.sync.PairingCode
import com.lmchat.mobile.sync.Servers
import com.lmchat.mobile.sync.Sync
import java.io.ByteArrayOutputStream
import java.io.File
import kotlin.random.Random
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Assume.assumeNotNull
import org.junit.Before
import org.junit.Test

private const val PASSPHRASE = "violet harbor clock sandwich"
private const val CODE = "012345678901234567890123456789"

/** Backups and syncing, with one store for each device. The desktop app has the same tests in exchange.rs. */
class ExchangeTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val file = File(context.cacheDir, "test.lmchat")
    private var one = Store(context, "one.db")
    private var two = Store(context, "two.db")

    @Before
    @After
    fun clean() {
        one.close()
        two.close()
        for (name in listOf("one.db", "two.db")) context.deleteDatabase(name)
        file.delete()
        one = Store(context, "one.db")
        two = Store(context, "two.db")
    }

    private suspend fun problem(work: suspend () -> Unit): String {
        try {
            work()
        } catch (e: Problem) {
            return e.message.orEmpty()
        }
        fail("there should be a problem")
        return ""
    }

    private suspend fun records(send: suspend (put: (JSONObject) -> Unit) -> Unit): List<JSONObject> {
        val out = ByteArrayOutputStream()
        send(RecordWriter(out)::put)
        val reader = RecordReader(out.toByteArray().inputStream())
        return generateSequence { reader.next() }.toList()
    }

    private suspend fun Store.take(from: Exchange.From, records: List<JSONObject>): Counts {
        val next = records.iterator()
        return Exchange(this).merge(from) { if (next.hasNext()) next.next() else null }
    }

    /** The same steps as over the network. Returns what was new on both. */
    private suspend fun sync(): Pair<Counts, Counts> {
        val (a, b) = Exchange(one) to Exchange(two)
        val ofOne = a.manifest()
        var newOnTwo = b.applyDeletions(ofOne)
        val ofTwo = b.manifest()
        val forOne = records { b.sendMissing(ofOne, it) }
        val newOnOne = a.applyDeletions(ofTwo) + one.take(Exchange.From.DEVICE, forOne)
        newOnTwo += two.take(Exchange.From.DEVICE, records { a.sendMissing(ofTwo, it) })
        return newOnOne to newOnTwo
    }

    private suspend fun Store.add(title: String, vararg texts: String): Long {
        val chat = saveChat(Chat(title = title, prompt = "Be brief.", model = "small"))
        texts.forEachIndexed { i, text -> addMessage(chat, fromUser = i % 2 == 0, text) }
        return chat
    }

    private suspend fun Store.find(title: String) = chats().single { it.title == title }
    private suspend fun Store.content() = chats().map { chat -> chat.title to messages(chat.id).map { it.text } }.sortedBy { it.first }

    @Test
    fun aBackupBringsEverythingBack() = runBlocking {
        val picture = ByteArrayOutputStream().also { Bitmap.createBitmap(30, 20, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
        val provider = one.saveProvider(null, "Home", "http://192.168.1.20:1234", "sk-secret")
        one.saveAssistant(null, "Poet", "Rhyme.")
        val chat = one.saveChat(Chat(title = "Lyrics \uD83C\uDF27", prompt = "Rhyme.", providerId = provider, model = "gemma", temperature = 0.4, contextSize = 9000))
        one.addMessage(chat, fromUser = true, "A line about rain", listOf(picture, picture.copyOf().also { it[it.size - 1] = 0 }))
        one.addMessage(chat, fromUser = false, "Drops", tokens = 3, speed = 20.5)
        one.addTranslation("", "English", "hola", "hello")
        one.encrypt(PASSPHRASE)
        val backups = Backups(context, one, "Test phone")
        assertEquals("There is no code for backups yet.", problem { backups.export(Uri.fromFile(file)) })
        backups.saveCode(CODE)
        val all = Counts(chats = 1, messages = 2, translations = 1, assistants = 1, servers = 1)
        assertEquals(all, backups.export(Uri.fromFile(file)))
        val bytes = file.readBytes().toString(Charsets.ISO_8859_1)
        assertFalse("rain" in bytes || "sk-secret" in bytes)

        val other = Backups(context, two, "Other phone")
        assertNull("the code is needed", other.look(Uri.fromFile(file), null))
        assertEquals("This code doesn't fit the backup.", problem { other.look(Uri.fromFile(file), CODE.reversed()) })
        assertEquals("Test phone" to all, other.look(Uri.fromFile(file), CODE)!!.let { it.device to it.counts })
        assertEquals(all, other.import(Uri.fromFile(file), CODE))
        val restored = two.chats().single()
        val server = two.providers().single()
        assertEquals(Chat(restored.id, "Lyrics \uD83C\uDF27", "Rhyme.", server.id, "gemma", 0.4), restored)
        assertEquals(listOf("Home", "http://192.168.1.20:1234", false), listOf(server.name, server.address, server.hasKey))
        val (question, answer) = two.messages(restored.id)
        assertEquals("A line about rain" to 2, question.text to question.images.size)
        assertArrayEquals(picture, two.image(question.images.first()))
        assertEquals(listOf("Drops", 3L, 20.5), listOf(answer.text, answer.tokens, answer.speed))
        assertEquals("hello", two.translations().single().result)
        assertEquals("Poet" to "Rhyme.", two.assistants().single().let { it.name to it.prompt })
        assertEquals("nothing is there twice", Counts(), other.import(Uri.fromFile(file), CODE))

        // A backup also brings back what was deleted, and the next sync keeps it.
        two.deleteChat(restored.id)
        assertEquals(Counts(chats = 1, messages = 2), other.import(Uri.fromFile(file), CODE))
        sync()
        assertEquals(1 to 1, one.chats().size to two.chats().size)

        one.lock()
        assertEquals("LM Chat is locked.", problem { backups.export(Uri.fromFile(file)) })
        assertEquals("nothing of it stays in the app", emptyList<String>(), context.cacheDir.list()!!.filter { it.endsWith(".part") })
    }

    @Test
    fun damagedFilesAreNotImported() = runBlocking {
        one.add("A chat", "x".repeat(300_000))
        val backups = Backups(context, one, "Test phone")
        backups.saveCode(CODE)
        backups.export(Uri.fromFile(file))
        val good = file.readBytes()
        val other = Backups(context, two, "Other phone")
        file.writeBytes(good.copyOf(good.size - 10))
        assertEquals("This backup is damaged or incomplete.", problem { other.import(Uri.fromFile(file), CODE) })
        file.writeBytes(good.copyOf().also { it[200_000] = (it[200_000] + 1).toByte() })
        assertEquals("This backup is damaged or incomplete.", problem { other.import(Uri.fromFile(file), CODE) })
        file.writeText("Some text that is long enough to have a salt")
        assertEquals("This file is not a backup of LM Chat.", problem { other.look(Uri.fromFile(file), null) })
        assertEquals(0, two.chats().size)
    }

    @Test
    fun syncingGivesBothTheSame() = runBlocking {
        one.add("First", "a", "b")
        two.add("Second", "c")
        two.addTranslation("German", "English", "Hallo", "Hello")
        one.saveAssistant(null, "Poet", "Rhyme.")
        val (newOnOne, newOnTwo) = sync()
        assertEquals(Counts(chats = 1, messages = 1, translations = 1), newOnOne)
        assertEquals(Counts(chats = 1, messages = 2, assistants = 1), newOnTwo)
        assertEquals(listOf("First" to listOf("a", "b"), "Second" to listOf("c")), one.content())
        assertEquals(one.content(), two.content())
        assertEquals("nothing is left to do", Counts() to Counts(), sync())

        // Both write in the same chat, and both change its title. The later title counts.
        one.addMessage(one.find("First").id, fromUser = true, "from one")
        two.addMessage(two.find("First").id, fromUser = true, "from two")
        one.saveChat(one.find("First").copy(title = "Earlier title"))
        Thread.sleep(5)
        two.saveChat(two.find("First").copy(title = "Later title", temperature = 0.1))
        sync()
        assertEquals(listOf("a", "b", "from one", "from two"), one.content().toMap()["Later title"])
        assertEquals(one.content(), two.content())
        assertEquals(0.1, one.find("Later title").temperature, 0.0)

        // A reply that was replaced
        val old = one.messages(one.find("Later title").id)[1]
        one.deleteMessage(old.id)
        one.addMessage(one.find("Later title").id, fromUser = false, "better")
        sync()
        assertEquals(listOf("a", "from one", "from two", "better"), two.content().toMap()["Later title"])
    }

    @Test
    fun deletedChatsStayDeletedUnlessTheyAreUsedAgain() = runBlocking {
        one.add("Gone", "a")
        one.add("Goes on", "a")
        one.addTranslation("German", "English", "Hallo", "Hello")
        sync()
        one.deleteChat(one.find("Gone").id)
        one.deleteTranslation(null)
        assertEquals("messages that go with their chat are not remembered", 2, one.read { db -> db.rows("SELECT uid FROM deleted") { } }.size)
        assertEquals(Counts(deleted = 2), sync().second)
        assertEquals(listOf("Goes on"), two.chats().map { it.title })
        assertEquals(0, two.translations().size)

        one.deleteChat(one.find("Goes on").id)
        Thread.sleep(5)
        two.addMessage(two.find("Goes on").id, fromUser = true, "still here")
        sync()
        assertEquals(listOf("Goes on" to listOf("a", "still here")), one.content())
        assertEquals(one.content(), two.content())
    }

    @Test
    fun aSyncOnlyWorksWhileOpen() = runBlocking {
        one.add("A chat", "a")
        one.encrypt(PASSPHRASE)
        two.encrypt(PASSPHRASE)
        sync()
        assertEquals(one.content(), two.content())
        one.lock()
        assertEquals("LM Chat is locked.", problem { Exchange(one).manifest() })
        assertEquals("LM Chat is locked.", problem { one.take(Exchange.From.DEVICE, listOf(record("translation", "uid" to "a".repeat(32), "from" to "", "to" to "", "source" to "s", "result" to "r", "created_at" to 1))) })
        assertEquals("The computer says no", problem { two.take(Exchange.From.DEVICE, listOf(record("failed", "message" to "The computer says no"))) })
    }

    /** What the desktop app can send and the phone has no place for, and pictures that are too large for it. */
    @Test
    fun takesWhatItCanUseFromAComputer() = runBlocking {
        val provider = one.saveProvider(null, "My PC", "http://192.168.1.20:1234", "")
        val noise = Bitmap.createBitmap(2400, 1800, Bitmap.Config.ARGB_8888).apply { setPixels(Random(1).let { r -> IntArray(2400 * 1800) { r.nextInt() or (0xff shl 24) } }, 0, 2400, 0, 0, 2400, 1800) }
        val photo = ByteArrayOutputStream().also { noise.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
        assertTrue(photo.size > 10_000_000)
        fun uid(n: Int) = "$n".padStart(32, 'a')
        fun chat(n: Int, kind: String) = record(
            "chat", "uid" to uid(n), "kind" to kind, "title" to "Chat $n", "prompt" to "", "persona" to "general", "server" to "http://localhost:1234/v1",
            "model" to "small", "temperature" to 0.7, "folder" to null, "created_at" to 1000, "edited_at" to 0, "active_at" to 3000,
        )
        fun message(n: Int, role: String, text: String) = record("message", "uid" to uid(n), "role" to role, "text" to text, "created_at" to 1000 + n, "tokens" to null, "speed" to null, "cost" to 0.1, "stage" to null)
        val sent = listOf(
            record("head", "version" to 1, "app" to "Windows", "device" to "PC", "created_at" to 1),
            record("server", "name" to "LM Studio", "address" to "http://localhost:5555/v1", "kind" to "lm-studio"),
            record("server", "name" to "OpenAI", "address" to "https://api.openai.com/v1", "kind" to "openai-compatible"),
            record("persona", "uid" to uid(1), "kind" to "agent", "name" to "Editor", "prompt" to "Edit.", "tools" to null, "edited_at" to 1),
            record("imported", "ids" to null),
            chat(2, "agent"),
            message(3, "user", "Crop it"),
            chat(4, "chat"),
            message(5, "system", "hidden"),
            message(6, "user", PicturesInText.join("What is this?", listOf(photo))),
            message(7, "assistant", "Noise"),
            record("something_new", "value" to 1),
        )
        val next = sent.drop(1).iterator()
        val usable = Counts(chats = 1, messages = 2, servers = 1)
        assertEquals(usable, Exchange.count(sent.first()) { if (next.hasNext()) next.next() else null })
        assertEquals(usable, one.take(Exchange.From.BACKUP, sent))
        val chat = one.chats().single()
        assertEquals(listOf("Chat 4", provider, "small"), listOf(chat.title, chat.providerId, chat.model))
        val (question, answer) = one.messages(chat.id)
        assertEquals("What is this?" to "Noise", question.text to answer.text)
        val smaller = one.image(question.images.single())!!
        assertTrue("${smaller.size}", smaller.size < photo.size / 4)
        assertTrue(BitmapFactory.decodeByteArray(smaller, 0, smaller.size).width in 1560..1568)
    }

    private suspend fun Store.servers() = providers().map { Triple(it.name, it.address, connection(it.id).key) }

    /** The same rules as in servers.rs. */
    @Test
    fun serversOfAComputer() = runBlocking {
        var known = emptyMap<String, Heard>()
        suspend fun sync(vararg sent: Triple<String, String, String?>, hosts: List<String> = listOf("192.168.1.5")): Int {
            val servers = Servers(one, hosts, known)
            servers.start()
            val new = sent.sumOf { (name, address, key) -> servers.take(record("server", "name" to name, "address" to address, "kind" to "lm-studio").apply { key?.let { put("key", it) } }).servers }
            known = servers.known
            return new
        }
        one.saveProvider(null, "Termux", "http://localhost:8080", "")
        one.saveProvider(null, "Living room", "http://192.168.1.20:1234", "")
        val online = one.saveProvider(null, "Mine", "https://api.example.com", "sk-phone")
        val work = Triple<String, String, String?>("Work", "https://api.example.com/v1", "sk-work")
        val studio = Triple<String, String, String?>("LM Studio", "http://localhost:1234/v1", null)
        assertEquals(1, sync(studio, work, Triple("Odd", "nonsense", null)))
        val mine = listOf(Triple("Termux", "http://localhost:8080", ""), Triple("Living room", "http://192.168.1.20:1234", ""), Triple("Mine", "https://api.example.com", "sk-phone"))
        assertEquals("it looks like the one in the living room, but is another", mine + Triple("LM Studio", "http://192.168.1.5:1234/v1", ""), one.servers())
        assertEquals(0, sync(studio, work))

        // The computer has another address now. That is not worth a message.
        assertEquals(0, sync(studio, work, hosts = listOf("192.168.1.9", "192.168.1.5")))
        assertEquals("http://192.168.1.9:1234/v1", one.providers().last().address)
        // Changed on the computer, then only on the phone
        assertEquals(2, sync(studio.copy(first = "Studio", third = "sk-studio"), work.copy(third = "sk-new"), hosts = listOf("192.168.1.9", "192.168.1.5")))
        assertEquals(listOf(Triple("Mine", "https://api.example.com", "sk-new"), Triple("Studio", "http://192.168.1.9:1234/v1", "sk-studio")), one.servers().takeLast(2))
        one.saveProvider(online, "Mine", "https://api.example.com", "sk-own")
        assertEquals(0, sync(work.copy(third = "sk-new"), work.copy(third = null)))
        assertEquals("sk-own", one.connection(online).key)

        // One that was deleted here stays away.
        one.deleteProvider(online)
        assertEquals(0, sync(work))
        assertEquals(3, one.providers().size)
        assertFalse("sk-" in known.toString())

        // For the computer
        one.saveProvider(null, "Proxy", "https://me:secret@proxy.example", "")
        suspend fun sent(withKeys: Boolean) = Servers(one, listOf("192.168.1.9"), known).records(withKeys).map { Triple(it.getString("name"), it.getString("address"), if (it.has("key")) it.getString("key") else null) }
        val living = Triple("Living room", "http://192.168.1.20:1234", null)
        assertEquals(listOf(living, Triple("Studio", "http://localhost:1234/v1", null)), sent(withKeys = false))
        assertEquals(listOf(living, Triple("Studio", "http://localhost:1234/v1", "sk-studio"), Triple("Proxy", "https://me:secret@proxy.example", null)), sent(withKeys = true))
    }

    /**
     * With the desktop app's own code. On the PC, start `cargo test serve_for_a_phone -- --ignored --nocapture` in
     * src-tauri, and pass the code that it shows to this test as the argument "code".
     */
    @Test
    fun syncsWithTheDesktopApp() = runBlocking {
        val code = InstrumentationRegistry.getArguments().getString("code")?.let(PairingCode::read)
        assumeNotNull(code)
        val picture = ByteArray(200_000) { (it * 31).toByte() }
        val long = "A long message \uD83D\uDE00 ".repeat(20_000)
        val chat = one.add("From the phone", long, "An answer")
        one.addMessage(chat, fromUser = true, "With a picture", listOf(picture))
        one.saveProvider(null, "Online", "https://api.example.com", "sk-phone")
        val sync = Sync(one, "Test phone")
        val computer = sync.pair(code!!)
        assertEquals(computer, sync.computers().single())
        assertEquals("a code works once", "This code is not valid anymore. Show a new one on the computer.", problem { sync.pair(code) })

        val first = sync.sync(computer)
        assertEquals(Counts(chats = 1, messages = 2, servers = 1) to Counts(chats = 1, messages = 3, servers = 1), first.here to first.there)
        val studio = Triple("LM Studio", "http://10.0.2.2:1234/v1", "sk-computer")
        assertEquals("localhost on the computer is the computer", studio, one.servers().last())
        assertEquals(one.providers().last().id, one.find("From the computer").providerId)
        val (question, answer) = one.messages(one.find("From the computer").id)
        assertEquals(listOf("Hello from the computer", "**Hi!**", 3L, 21.5), listOf(question.text, answer.text, answer.tokens, answer.speed))
        assertNotNull(sync.computers().single().last)
        sync.sync(computer).let { assertEquals(Counts() to Counts(), it.here to it.there) }

        // Everything that the phone sent comes back from the computer as it was.
        val other = Sync(two, "Second phone")
        two.saveSecret("computer:${computer.id}", one.secrets().getValue("computer:${computer.id}"))
        two.saveSecret("computer:${computer.id}", JSONObject(two.secrets().getValue("computer:${computer.id}")).apply { remove("servers") }.toString())
        assertEquals(Counts(chats = 2, messages = 5, servers = 2), other.sync(other.computers().single()).here)
        assertEquals(listOf(studio, Triple("Online", "https://api.example.com/v1", "sk-phone")), two.servers())
        assertEquals(one.content(), two.content())
        assertArrayEquals(picture, two.image(two.messages(two.find("From the phone").id).last().images.single()))
        two.deleteChat(two.find("From the phone").id)
        assertEquals(1, other.sync(other.computers().single()).there.deleted)
        assertEquals(1, sync.sync(computer).here.deleted)
        assertEquals(listOf("From the computer"), one.chats().map { it.title })
    }
}
