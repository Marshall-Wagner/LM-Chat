package com.lmchat.mobile.chat;

import static org.junit.Assert.assertEquals;

import java.util.Collections;
import java.util.List;
import org.junit.Test;

public class ContextWindowTest {
    @Test
    public void oldestMessagesAreLeftOutFirst() {
        List<Integer> tokens = Collections.nCopies(10, 100);
        assertEquals(0, ContextWindow.firstToSend(tokens, 1000));
        assertEquals(7, ContextWindow.firstToSend(tokens, 350));
        // The question itself always goes out.
        assertEquals(9, ContextWindow.firstToSend(tokens, -50));
        assertEquals(0, ContextWindow.firstToSend(List.of(), 100));
    }

    @Test
    public void tokensAreNotUnderestimated() {
        assertEquals(1, ContextWindow.estimateTokens(""));
        assertEquals(4, ContextWindow.estimateTokens("let x = 1;"));
        assertEquals(2, ContextWindow.estimateTokens("\u4f60\u597d"));
        assertEquals(1, ContextWindow.estimateTokens("\ud83d\ude00"));
    }

    @Test
    public void whatTheServerSaysComesFirst() {
        assertEquals(32_768, ContextWindow.sizeFor("gpt-5.4", 32_768));
        assertEquals(200_000, ContextWindow.sizeFor("anthropic/Claude-sonnet-5", null));
        assertEquals(8192, ContextWindow.sizeFor("some-local-model", null));
    }

    @Test
    public void thereIsAlwaysRoomForAReply() {
        assertEquals(1024, ContextWindow.roomForReply(4096));
        assertEquals(4096, ContextWindow.roomForReply(32_768));
        assertEquals(8192, ContextWindow.roomForReply(1_000_000));
    }
}
