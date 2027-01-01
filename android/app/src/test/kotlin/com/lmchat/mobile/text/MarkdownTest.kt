package com.lmchat.mobile.text

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkdownTest {
    private fun t(text: String) = Span.Text(text)

    @Test
    fun blocks() {
        val reply = """
            ## Title ##
            Some text
            in two lines

            ```kotlin
              val x = 1

            val y = 2
            ```
            > a quote
            > goes on
            ---
            last
        """.trimIndent()
        assertEquals(
            listOf(
                Block.Heading("Title", 2), Block.Text("Some text\nin two lines"), Block.Code("  val x = 1\n\nval y = 2", "kotlin"),
                Block.Quote("a quote\ngoes on"), Block.Rule, Block.Text("last"),
            ),
            splitBlocks(reply),
        )
        assertEquals(emptyList<Block>(), splitBlocks(""))
    }

    @Test
    fun codeThatIsStillBeingWritten() {
        assertEquals(listOf(Block.Code("val x", "")), splitBlocks("```\nval x"))
        assertEquals(listOf(Block.Text("#include <x>"), Block.Items(null, listOf(Item("")))), splitBlocks("#include <x>\n- "))
    }

    @Test
    fun lists() {
        val reply = "1. one\n   more\n2. two\n   - inside\n\n     ```\n     code\n       deeper\n     ```\n\n3. [x] done\n\nafter"
        assertEquals(
            listOf(
                Block.Items(1, listOf(Item("one\nmore"), Item("two\n- inside\n\n  ```\n  code\n    deeper\n  ```"), Item("done", done = true))),
                Block.Text("after"),
            ),
            splitBlocks(reply),
        )
        assertEquals(listOf(Block.Items(null, listOf(Item("a"), Item("b"))), Block.Items(5, listOf(Item("c")))), splitBlocks("- a\n* b\n5) c"))
        assertEquals("a year is not a list", listOf(Block.Text("2024 was good.\n-5 degrees\n**bold**")), splitBlocks("2024 was good.\n-5 degrees\n**bold**"))
    }

    @Test
    fun tables() {
        val reply = "| Name | Size |\n|:--|--:|\n| a `x|y` | 1 \\| 2 |\n| b |\ntext"
        assertEquals(
            listOf(Block.Table(listOf("Name", "Size"), listOf(listOf("a `x|y`", "1 | 2"), listOf("b")), listOf(Align.START, Align.END)), Block.Text("text")),
            splitBlocks(reply),
        )
        assertEquals(listOf(Block.Text("a | b\nc | d")), splitBlocks("a | b\nc | d"))
    }

    @Test
    fun formattingInsideALine() {
        assertEquals(listOf(t("a "), Span.Bold(listOf(t("b "), Span.Italic(listOf(t("c"))))), t(" "), Span.Code("x*y*z")), splitSpans("a **b *c*** `x*y*z`"))
        assertEquals(listOf(Span.Struck(listOf(t("old"))), t(" "), Span.Italic(listOf(t("new"))), t("\n"), t("*")), splitSpans("~~old~~ _new_<br>\\*"))
        for (plain in listOf("src/**/a.ts and src/*.ts", "2 * 3 * 4", "my_file_name", "__init__", "C:\\_folder", "a ** b", "5*3*2")) {
            assertEquals(listOf(t(plain)), splitSpans(plain).fold(listOf(t(""))) { all, span -> listOf(t(all[0].text + (span as Span.Text).text)) })
        }
    }

    @Test
    fun links() {
        assertEquals(
            listOf(t("see "), Span.Link("https://a.example/x_(y)?b=1", listOf(t("https://a.example/x_(y)?b=1"))), t(").")),
            splitSpans("see https://a.example/x_(y)?b=1)."),
        )
        // The address is shown, because the name can claim anything.
        assertEquals(listOf(Span.Link("https://evil.example", listOf(t("my bank"), t(" (https://evil.example)")))), splitSpans("[my bank](https://evil.example)"))
        assertEquals(listOf(t("[x](javascript:alert(1))")), splitSpans("[x](javascript:alert(1))"))
        assertTrue(splitSpans("[x](https://bank.example@evil.example/)").none { it is Span.Link })
        assertTrue(isWebAddress("https://a.example/b?c=d#e") && !isWebAddress("https://a@b.example") && !isWebAddress("file:///x") && !isWebAddress("https://"))
    }

    @Test
    fun longTextsDontOverflow() {
        val long = "[" + "a".repeat(200_000) + " **b " + "`".repeat(3000) + " https://x.example/" + "(".repeat(5000)
        assertTrue(splitSpans(long).isNotEmpty())
        assertEquals(1, splitBlocks(">".repeat(20_000)).size)
    }

    @Test
    fun thoughtsAreRemoved() {
        assertEquals("Hola", withoutThoughts("<think>\nhmm\n</think>\n\nHola "))
        assertEquals("", withoutThoughts(" <think>not done"))
        assertEquals("a <think> b", withoutThoughts("a <think> b"))
        assertFalse(withoutThoughts("<think></think>").isNotEmpty())
    }
}
