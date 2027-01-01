package com.lmchat.mobile.chat;

import java.util.List;
import java.util.Locale;
import java.util.Map;

/** How much a model can read at once, and what to leave out if a chat gets longer. */
public final class ContextWindow {
    /** For servers that don't report a size. */
    public static final int DEFAULT = 8192;

    /** A picture costs about this many tokens, whatever its file size. */
    public static final int TOKENS_PER_IMAGE = 1000;

    /**
     * For online services that don't report a size. Models at home get the size their server gives
     * them, whatever they are called.
     */
    private static final Map<String, Integer> KNOWN = Map.ofEntries(
            Map.entry("gpt-4o", 128_000),
            Map.entry("gpt-4.1", 1_000_000),
            Map.entry("gpt-5", 400_000),
            Map.entry("gpt-6", 1_000_000),
            Map.entry("claude-", 200_000),
            Map.entry("gemini-", 1_000_000),
            Map.entry("deepseek-v4", 1_000_000),
            Map.entry("glm-5", 200_000),
            Map.entry("grok-4", 500_000),
            Map.entry("kimi-k", 256_000));

    private ContextWindow() {}

    /**
     * Rough number of tokens, rather too many than too few: a chat that turns out longer than
     * expected doesn't fit. Code has about three characters per token, Chinese about one.
     */
    public static int estimateTokens(String text) {
        int ascii = 0;
        int other = 0;
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (c < 128) {
                ascii++;
            } else if (!Character.isLowSurrogate(c)) {
                other++;
            }
        }
        return Math.max(1, (ascii + 2) / 3 + other);
    }

    /** `reported` is what the server says, or null. */
    public static int sizeFor(String model, Integer reported) {
        if (reported != null) {
            return reported;
        }
        String name = model.substring(model.lastIndexOf('/') + 1).toLowerCase(Locale.ROOT);
        return KNOWN.entrySet().stream()
                .filter(known -> name.startsWith(known.getKey()))
                .map(Map.Entry::getValue)
                .findFirst()
                .orElse(DEFAULT);
    }

    /** What is kept free, so that the model has room to answer. */
    public static int roomForReply(int size) {
        return Math.min(8192, Math.max(1024, size / 8));
    }

    /**
     * The first message to send, given the tokens of each. The last one always goes out, even if
     * it is too long on its own.
     */
    public static int firstToSend(List<Integer> tokens, int budget) {
        int first = tokens.size();
        int used = 0;
        while (first > 0) {
            int next = tokens.get(first - 1);
            if (used + next > budget && first < tokens.size()) {
                break;
            }
            used += next;
            first--;
        }
        return first;
    }
}
