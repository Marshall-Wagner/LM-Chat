package com.lmchat.mobile

import android.accessibilityservice.AccessibilityService
import android.app.ActivityManager
import android.content.Intent
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.test.espresso.Espresso
import androidx.test.platform.app.InstrumentationRegistry
import com.lmchat.mobile.data.Chat
import com.lmchat.mobile.data.Vault
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test

private const val PASSPHRASE = "violet harbor clock sandwich"

/** Uses the app like a person would, with a made-up server. This deletes everything in the debug version of the app. */
@OptIn(ExperimentalTestApi::class)
class AppTest {
    @get:Rule
    val screen = createAndroidComposeRule<MainActivity>()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val app = instrumentation.targetContext.applicationContext as LmChat
    private val web = MockWebServer()
    private val address get() = "http://localhost:${web.port}"

    /** What the server answers, and what it was sent */
    private val answers = LinkedBlockingQueue<MockResponse>()
    private val requests = LinkedBlockingQueue<JSONObject>()

    @Before
    fun start() {
        web.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse = when (request.path) {
                "/v1/models" -> MockResponse().setBody("""{"data":[{"id":"maker/small-model"},{"id":"maker/other-model"}]}""")
                "/api/v0/models" -> MockResponse().setBody("""{"data":[{"id":"maker/small-model","type":"vlm","state":"loaded","loaded_context_length":4096,"max_context_length":32768}]}""")
                "/v1/chat/completions" -> {
                    requests += JSONObject(request.body.readUtf8())
                    answers.poll() ?: MockResponse().setResponseCode(500).setBody("no answer left")
                }
                else -> MockResponse().setResponseCode(404)
            }
        }
        web.start()
        empty()
        // It was started before this, with whatever was there.
        screen.activityRule.scenario.recreate()
    }

    @After
    fun stop() {
        empty()
        web.shutdown()
    }

    private fun empty() = runBlocking {
        app.replies.stopAll()
        app.translator.clear()
        with(app.store) {
            open()
            skipPassphrase()
            if (vault.value == Vault.LOCKED) unlock(PASSPHRASE)
            if (vault.value == Vault.OPEN) stopEncrypting(PASSPHRASE)
            chats().forEach { deleteChat(it.id) }
            providers().forEach { deleteProvider(it.id) }
            assistants().forEach { deleteAssistant(it.id) }
            deleteTranslation(null)
            for (name in listOf("chat_model", "translate_model", "translate_from", "translate_to")) saveSetting(name, if (name == "translate_to") "English" else "")
        }
    }

    private fun answer(vararg pieces: String, tokens: Int = 12) = MockResponse().setBody(
        pieces.joinToString("") { "data: ${JSONObject().put("choices", JSONArray().put(JSONObject().put("delta", JSONObject().put("content", it))))}\n\n" } +
            """data: {"choices":[],"usage":{"completion_tokens":$tokens},"stats":{"tokens_per_second":33.3}}""" + "\n\ndata: [DONE]\n\n",
    )

    private fun wait(text: String) = wait(hasText(text))
    private fun wait(matcher: SemanticsMatcher) = screen.waitUntilAtLeastOneExists(matcher, 10_000)
    private fun gone(text: String) = screen.waitUntilDoesNotExist(hasText(text), 10_000)
    private fun tap(text: String) = tap(hasText(text))
    private fun tap(matcher: SemanticsMatcher) {
        wait(matcher and hasClickAction())
        val node = screen.onNode(matcher and hasClickAction())
        try {
            // It can be below the keyboard.
            node.performScrollTo()
        } catch (_: AssertionError) {
            // This part of the screen doesn't scroll.
        }
        node.performClick()
    }
    private fun type(field: String, text: String) = screen.onNode(hasText(field) and hasSetTextAction()).performTextReplacement(text)

    private fun addServer() = runBlocking {
        val id = app.store.saveProvider(null, "My server", address, "")
        app.store.saveSetting("chat_model", "$id/maker/small-model")
        id
    }

    private fun ask(text: String) {
        type("Message", text)
        tap(hasContentDescription("Send"))
    }

    @Test
    fun fromAnEmptyAppToTheFirstReply() {
        tap("Add a server")
        type("Address", "localhost")
        tap("Test")
        wait("The address has to start with http:// or https://")
        type("Address", address)
        type("API key", "sk-test")
        tap("Test")
        wait("It works. The server has 2 models.")
        tap("Save")
        wait(address)
        tap("Chat")
        tap("Choose a model")
        tap("maker/small-model")
        gone("Search models")

        answers += answer("Hello, **you", "**!\n\n| a | b |\n|---|---|\n| one | two |")
        ask("Hi there\nsecond line")
        wait("Hello, you!")
        wait("two")
        wait("12 tokens, 33.3 tokens/s")
        val sent = requests.poll(5, TimeUnit.SECONDS)!!
        assertEquals("maker/small-model", sent.getString("model"))
        assertEquals("Hi there\nsecond line", sent.getJSONArray("messages").getJSONObject(0).getString("content"))
        assertEquals("the title is the first line", "Hi there", runBlocking { app.store.chats().single().title })

        answers += answer("Another one")
        tap("Try again")
        wait("Another one")
        gone("Hello, you!")
        assertEquals(1, requests.poll(5, TimeUnit.SECONDS)!!.getJSONArray("messages").length())
    }

    @Test
    fun aFailedReplyKeepsEverything() {
        addServer()
        screen.activityRule.scenario.recreate()
        wait("small-model")
        answers += answer("The first reply")
        ask("A question")
        wait("The first reply")
        // No answer is left, so this fails.
        tap("Try again")
        wait("The server answered with an error (500): no answer left")
        wait("The first reply")
        answers += answer("A better reply")
        tap("Try again")
        wait("A better reply")
        gone("The first reply")
        gone("The server answered with an error (500): no answer left")
    }

    @Test
    fun chatsCanBeRenamedAndDeleted() {
        runBlocking {
            for (title in listOf("First chat", "Second chat")) {
                app.store.addMessage(app.store.saveChat(Chat(title = title)), fromUser = true, "In the ${title.lowercase()}")
            }
        }
        tap(hasContentDescription("Chats"))
        tap("First chat")
        wait("In the first chat")
        tap(hasContentDescription("Chats"))
        tap(hasContentDescription("Options for First chat"))
        tap("Rename")
        type("Name", "A new name")
        tap("Save")
        wait(hasContentDescription("Options for A new name"))
        tap(hasContentDescription("Options for A new name"))
        tap("Delete")
        wait("Delete this chat?")
        tap("Delete")
        gone("A new name")
        assertEquals(listOf("Second chat"), runBlocking { app.store.chats().map { it.title } })
        wait(hasText("New chat"))
    }

    @Test
    fun anAssistantGivesInstructions() {
        addServer()
        tap("Settings")
        tap("Add an assistant")
        type("Name", "Pirate")
        type("Instructions for the model", "Talk like a pirate.")
        tap("Save")
        wait("Pirate")
        tap("Chat")
        screen.activityRule.scenario.recreate()
        wait("small-model")
        tap(hasContentDescription("Chat settings"))
        tap("General")
        tap("Pirate")
        type("Context size in tokens", "5000")
        Espresso.closeSoftKeyboard()
        instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
        gone("Context size in tokens")
        answers += answer("Arr!")
        ask("Hello")
        wait("Arr!")
        val first = requests.poll(5, TimeUnit.SECONDS)!!.getJSONArray("messages").getJSONObject(0)
        assertEquals("system" to "Talk like a pirate.", first.getString("role") to first.getString("content"))
        assertEquals(5000, runBlocking { app.store.chats().single().contextSize })
    }

    @Test
    fun aTranslationIsSavedInTheHistory() {
        addServer()
        tap("Translate")
        type("Text to translate", "Guten Morgen")
        answers += answer("<think>\nGerman\n</think>\n\n", "Good morning")
        tap(hasText("Translate") and !hasText("Text to translate") and SemanticsMatcher.keyNotDefined(SemanticsProperties.Selected))
        wait("Good morning")
        val messages = requests.poll(5, TimeUnit.SECONDS)!!.getJSONArray("messages")
        assertTrue(messages.getJSONObject(0).getString("content").endsWith("Detect the language of the text and translate it to English."))
        assertEquals("Guten Morgen", messages.getJSONObject(1).getString("content"))
        tap("Clear")
        gone("Good morning")
        tap(hasContentDescription("History"))
        tap("Guten Morgen")
        gone("History")
        wait("Good morning")
    }

    @Test
    fun encryptedChatsNeedThePassphrase() {
        val chat = runBlocking { app.store.saveChat(Chat(title = "Secret plans")).also { app.store.addMessage(it, fromUser = true, "Nobody may read this") } }
        tap(hasContentDescription("Chats"))
        tap("Secret plans")
        wait("Nobody may read this")
        tap("Settings")
        tap("Encrypt with a passphrase")
        type("New passphrase", "passwordpassword")
        type("New passphrase again", "passwordpassword")
        tap("Encrypt")
        wait("This passphrase is easy to guess. Four or more random words are a good choice.")
        type("New passphrase", PASSPHRASE)
        tap("Encrypt")
        wait("The two passphrases are not the same.")
        type("New passphrase again", PASSPHRASE)
        tap("Encrypt")
        tap("Lock now")
        wait("LM Chat is locked")
        gone("Nobody may read this")

        type("Passphrase", "not the right one")
        tap("Unlock")
        wait("This is not the right passphrase.")
        type("Passphrase", PASSPHRASE)
        tap("Unlock")
        tap(hasContentDescription("Chats"))
        tap("Secret plans")
        wait("Nobody may read this")
        assertEquals(1, runBlocking { app.store.messages(chat).size })
    }

    @Test
    fun theAppLocksItselfAfterTheUserLeaves() {
        runBlocking {
            app.store.encrypt(PASSPHRASE)
            app.autoLock.setMinutes(1)
        }
        instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
        Thread.sleep(1500)
        returnToApp()
        wait("New chat")
        assertEquals("a minute is not over yet", Vault.OPEN, app.store.vault.value)
        runBlocking { app.autoLock.setMinutes(0) }
        instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
        waitFor("it is locked") { app.store.vault.value == Vault.LOCKED }
        returnToApp()
        wait("LM Chat is locked")
        runBlocking { app.autoLock.setMinutes(5) }
    }

    @Test
    fun aSlowReplyArrivesWhileTheAppIsInTheBackground() {
        addServer()
        screen.activityRule.scenario.recreate()
        wait("small-model")
        answers += answer("Finally").setHeadersDelay(6, TimeUnit.SECONDS)
        ask("Take your time")
        wait("Waiting for the server")
        instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
        waitFor("the service keeps the app running") { service()?.foreground == true }
        waitFor("the reply is saved") { runBlocking { app.store.messages(app.store.chats().single().id).lastOrNull()?.text == "Finally" } }
        waitFor("the service ends by itself") { service() == null }
        returnToApp()
        wait("Finally")
    }

    private fun returnToApp() = app.startActivity(Intent(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))

    private fun waitFor(what: String, isTrue: () -> Boolean) {
        val end = System.currentTimeMillis() + 12_000
        while (!isTrue()) {
            assertTrue(what, System.currentTimeMillis() < end)
            Thread.sleep(100)
        }
    }

    @Suppress("DEPRECATION") // It still lists the app's own services.
    private fun service() = app.getSystemService(ActivityManager::class.java).getRunningServices(10).find { it.service.className == ReplyService::class.java.name }
}
