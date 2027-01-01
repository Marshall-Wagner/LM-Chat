package com.lmchat.mobile.crypto;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import org.junit.Test;

public class CryptoTest {
    private static final byte[] SALT = Hex.decode("000102030405060708090a0b0c0d0e0f");

    /** These come from the Rust code of the desktop app. */
    @Test
    public void worksLikeTheDesktopApp() throws Exception {
        String[][] samples = {
            {
                "maple canyon orbit",
                "b0933423cffcb0479c86129e61acc05e9a4bdede77e9f2a97424e3d14b431b79",
                "0b1e09fed2ee5c16f1fd3380:40492d3fae435be9bf3c88684b619f98043f80dc838cf26023eeaf71b4bdb5ed8d",
            },
            {
                "gr\u00fcne \u00c4pfel \u4f60\u597d \ud83d\ude00!",
                "71324046cfd8eec6896ba25aa751f1252bbd86215bd92e17d710102dda7c859a",
                "08575d9a7b25155f27422a8e:e410d3d7f3ab694ea125f99264b10650a5e1b1ee6935a85c2d250f548d70bd9b90",
            },
        };
        for (String[] sample : samples) {
            VaultKeys keys = VaultKeys.derive(sample[0], SALT);
            assertEquals(sample[1], Hex.encode(keys.verifier()));
            assertEquals("Hello \u4f60\u597d \ud83d\ude00", keys.box().decrypt(sample[2]));
        }
    }

    @Test
    public void onlyTheRightPassphraseMatches() throws Exception {
        VaultKeys keys = VaultKeys.derive("maple canyon orbit", SALT);
        assertTrue(keys.matches(keys.verifier()));
        assertFalse(VaultKeys.derive("maple canyon Orbit", SALT).matches(keys.verifier()));
        assertFalse(VaultKeys.derive("maple canyon orbit", VaultKeys.newSalt()).matches(keys.verifier()));
        assertFalse(keys.matches(new byte[0]));

        // Whoever has the file has the verifier. It must not open anything.
        String secret = keys.box().encrypt("secret");
        assertThrows(GeneralSecurityException.class, () -> new SecretBox(keys.verifier()).decrypt(secret));
    }

    @Test
    public void textAndBytesComeBack() throws Exception {
        SecretBox box = VaultKeys.derive("maple canyon orbit", SALT).box();
        for (String text : new String[] {"", "plain", "\u4f60\u597d: hi", "ab:cd", "\ud83d\ude00 : ok"}) {
            assertEquals(text, box.decrypt(box.encrypt(text)));
            byte[] bytes = text.getBytes(StandardCharsets.UTF_8);
            assertArrayEquals(bytes, box.decrypt(box.encrypt(bytes)));
        }
        assertNotEquals(box.encrypt("same"), box.encrypt("same"));
    }

    @Test
    public void changedValuesAreNoticed() throws Exception {
        SecretBox box = VaultKeys.derive("maple canyon orbit", SALT).box();
        String stored = box.encrypt("hello");
        char last = stored.charAt(stored.length() - 1);
        String changed = stored.substring(0, stored.length() - 1) + (last == '0' ? '1' : '0');
        for (String bad : new String[] {changed, "", ":", "hello", "12:30", "zz:zz", stored + ":", "\u0661\u0662:\u0661\u0662"}) {
            assertThrows(bad, GeneralSecurityException.class, () -> box.decrypt(bad));
        }
        byte[] bytes = box.encrypt(new byte[] {1, 2, 3});
        bytes[bytes.length - 1] ^= 1;
        assertThrows(GeneralSecurityException.class, () -> box.decrypt(bytes));
        assertThrows(GeneralSecurityException.class, () -> box.decrypt(new byte[5]));

        box.close();
        assertThrows(GeneralSecurityException.class, () -> box.decrypt(stored));
    }

    @Test
    public void weakPassphrasesAreRefused() {
        String[] weak = {
            "", "short", "fourteen chars", "\u00e9".repeat(13), "aaaaaaaaaaaaaaaaaaaa", "123456789012345678", "abcdefghijklmnopqrst",
            "passwordpassword", "MyPassword12345", "qwertyuiop123456", "abc123abc123abc123", "x7!x7!x7!x7!x7!x7!",
        };
        for (String passphrase : weak) {
            assertNotNull(passphrase, Passphrase.problem(passphrase));
        }
        String[] good = {"maple canyon orbit", "correct horse battery staple", "Tr0ub4dor&3-xK9q", "my password is a purple whale"};
        for (String passphrase : good) {
            assertNull(passphrase, Passphrase.problem(passphrase));
        }
    }
}
