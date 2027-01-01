package com.lmchat.mobile.chat

import com.lmchat.mobile.data.Message
import org.junit.Assert.assertEquals
import org.junit.Test

class FittingTest {
    private fun messages(count: Int, length: Int) = List(count) { Message(it.toLong(), fromUser = it % 2 == 0, "a".repeat(length)) }

    private fun sent(messages: List<Message>, size: Int, prompt: String = "") = Replies.fitting(messages, prompt, size).map { it.id.toInt() }

    @Test
    fun shortChatsAreSentWhole() = assertEquals((0..6).toList(), sent(messages(7, 300), 8192))

    /** 1000 tokens each, and 1024 of the 4096 are kept free for the reply. */
    @Test
    fun longChatsLoseTheirOldestMessages() {
        assertEquals(listOf(4, 5, 6), sent(messages(7, 3000), 4096))
        // An answer without its question is left out as well.
        assertEquals(listOf(6), sent(messages(7, 3000), 4096, prompt = "x".repeat(600)))
    }

    @Test
    fun theQuestionAlwaysGoesOut() = assertEquals(listOf(6), sent(messages(7, 90_000), 4096))

    @Test
    fun picturesCount() {
        val withPictures = messages(7, 3).map { it.copy(images = if (it.fromUser) listOf(1, 2) else emptyList()) }
        assertEquals(listOf(6), sent(withPictures, 4096))
    }
}
