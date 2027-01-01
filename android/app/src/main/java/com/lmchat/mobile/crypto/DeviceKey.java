package com.lmchat.mobile.crypto;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.Key;
import java.security.KeyStore;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * Protects API keys while there is no passphrase. The key for that is in the Android Keystore:
 * the phone can use it, but nobody can read it or take it to another device.
 */
public final class DeviceKey {
    private static final String STORE = "AndroidKeyStore";
    private static final String NAME = "api-keys";
    private static final String MARK = "device:";

    private DeviceKey() {}

    public static boolean isProtected(String stored) {
        return stored.startsWith(MARK);
    }

    public static String protect(String text) throws GeneralSecurityException, IOException {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, key());
        byte[] encrypted = cipher.doFinal(text.getBytes(StandardCharsets.UTF_8));
        return MARK + Hex.encode(cipher.getIV()) + ":" + Hex.encode(encrypted);
    }

    public static String reveal(String stored) throws GeneralSecurityException, IOException {
        String[] parts = stored.substring(MARK.length()).split(":", -1);
        if (parts.length != 2) {
            throw new GeneralSecurityException("not a protected value");
        }
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, key(), new GCMParameterSpec(128, Hex.decode(parts[0])));
        return new String(cipher.doFinal(Hex.decode(parts[1])), StandardCharsets.UTF_8);
    }

    private static synchronized SecretKey key() throws GeneralSecurityException, IOException {
        KeyStore store = KeyStore.getInstance(STORE);
        store.load(null);
        Key existing = store.getKey(NAME, null);
        if (existing != null) {
            return (SecretKey) existing;
        }
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE);
        generator.init(new KeyGenParameterSpec.Builder(NAME, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build());
        return generator.generateKey();
    }
}
