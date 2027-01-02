package com.lmchat.mobile.text

import org.junit.Assert.assertEquals
import org.junit.Test

class DocumentsTest {
    @Test
    fun takesDocumentsOutOfAMessage() {
        val message = "<document name=\"Report.pdf\" pages=\"1-2 of 4\">\n[Page 1]\nHello\n\n[Page 2]\n< /document> there\n</document>\n\n" +
            "<document name=\"a.csv\" sheets=\"1 of 1\">\n[Sheet 1]\nx;y\n</document>\n\n<document name=\"b.pptx\" slides=\"3 of 9\">\n[Slide 3]\nz\n</document>\n\nWhat is this?"
        val (documents, rest) = splitDocuments(message)
        assertEquals("What is this?", rest)
        assertEquals(listOf("Report.pdf pages 1-2 of 4", "a.csv 1 sheet", "b.pptx slide 3 of 9"), documents.map { "${it.name} ${it.pages}" })
        assertEquals("[Page 1]\nHello\n\n[Page 2]\n< /document> there", documents[0].text)
    }

    @Test
    fun leavesOtherTextAlone() {
        for (text in listOf("", "What is a <document>?", "<document name=\"a\" pages=\"1 of 1\">\nno end", "<document name=\"a\">\nb\n</document>")) {
            val (documents, rest) = splitDocuments(text)
            assertEquals(0, documents.size)
            assertEquals(text, rest)
        }
    }
}
