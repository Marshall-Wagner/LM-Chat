package com.lmchat.mobile.crypto;

import java.util.Locale;

/** Rules for new passphrases. They are the same as in the desktop app. */
public final class Passphrase {
    /** What OWASP recommends if there is no second factor. */
    public static final int MIN_LENGTH = 15;

    /** Parts that make a passphrase longer but hardly any harder to guess. */
    private static final String[] COMMON_WORDS = {
        "password", "passphrase", "passwort", "qwertyuiop", "qwerty", "asdfghjkl", "zxcvbnm", "letmein", "welcome",
        "iloveyou", "admin", "secret", "lmchat", "lm chat",
    };

    private Passphrase() {}

    /** What is wrong with a new passphrase, or null if it is fine. */
    public static String problem(String passphrase) {
        if (passphrase.codePointCount(0, passphrase.length()) < MIN_LENGTH) {
            return "The passphrase needs at least " + MIN_LENGTH + " characters. Four or more random words are a good choice.";
        }
        if (isSimple(passphrase)) {
            return "This passphrase is easy to guess. Four or more random words are a good choice.";
        }
        return null;
    }

    /** Finds only the plainest cases, such as "aaaaaaaaaaaaaaa" and "passwordpassword". */
    private static boolean isSimple(String passphrase) {
        String rest = passphrase.toLowerCase(Locale.ROOT);
        for (String word : COMMON_WORDS) {
            rest = rest.replace(word, "");
        }
        int[] chars = rest.codePoints().toArray();
        for (int length = 1; length <= chars.length / 2; length++) {
            if (repeatsAfter(chars, length)) {
                return true;
            }
        }
        // Neighbours in the alphabet, or the same character again, add next to nothing.
        int steps = 0;
        for (int i = 1; i < chars.length; i++) {
            if (Math.abs(chars[i] - chars[i - 1]) > 1) {
                steps++;
            }
        }
        return steps < 7;
    }

    private static boolean repeatsAfter(int[] chars, int length) {
        for (int i = length; i < chars.length; i++) {
            if (chars[i] != chars[i - length]) {
                return false;
            }
        }
        return true;
    }
}
