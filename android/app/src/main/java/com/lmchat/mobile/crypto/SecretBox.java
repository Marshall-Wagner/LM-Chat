package com.lmchat.mobile.crypto;

import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.SecureRandom;
import java.util.Arrays;
import javax.crypto.Cipher;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;
import javax.crypto.spec.SecretKeySpec;

/**
 * Encrypts values with AES-256-GCM, which also notices if they were changed. Text is stored as
 * "hex(nonce):hex(ciphertext)", the same as in the desktop app.
 */
public final class SecretBox {
    private static final int NONCE_LENGTH = 12;
    private static final int TAG_BITS = 128;

    private final SecureRandom random = new SecureRandom();
    private final byte[] key;

    /** Takes over the key. `close` wipes it. */
    SecretBox(byte[] key) {
        if (key.length != 32) {
            throw new IllegalArgumentException("the key must have 32 bytes");
        }
        this.key = key;
    }

    public String encrypt(String text) throws GeneralSecurityException {
        byte[] nonce = newNonce();
        byte[] encrypted = run(Cipher.ENCRYPT_MODE, nonce, text.getBytes(StandardCharsets.UTF_8), 0);
        return Hex.encode(nonce) + ":" + Hex.encode(encrypted);
    }

    public String decrypt(String stored) throws GeneralSecurityException {
        String[] parts = stored.split(":", -1);
        if (parts.length != 2) {
            throw new GeneralSecurityException("not an encrypted value");
        }
        try {
            return new String(run(Cipher.DECRYPT_MODE, Hex.decode(parts[0]), Hex.decode(parts[1]), 0), StandardCharsets.UTF_8);
        } catch (IllegalArgumentException e) {
            throw new GeneralSecurityException("not an encrypted value", e);
        }
    }

    /** For pictures: the nonce followed by the ciphertext, without the detour through text. */
    public byte[] encrypt(byte[] data) throws GeneralSecurityException {
        byte[] nonce = newNonce();
        byte[] encrypted = run(Cipher.ENCRYPT_MODE, nonce, data, 0);
        byte[] stored = Arrays.copyOf(nonce, NONCE_LENGTH + encrypted.length);
        System.arraycopy(encrypted, 0, stored, NONCE_LENGTH, encrypted.length);
        return stored;
    }

    public byte[] decrypt(byte[] stored) throws GeneralSecurityException {
        if (stored.length < NONCE_LENGTH) {
            throw new GeneralSecurityException("not an encrypted value");
        }
        return run(Cipher.DECRYPT_MODE, Arrays.copyOf(stored, NONCE_LENGTH), stored, NONCE_LENGTH);
    }

    /** Wipes the key. The box can't be used afterwards. */
    public void close() {
        Arrays.fill(key, (byte) 0);
    }

    private byte[] newNonce() {
        byte[] nonce = new byte[NONCE_LENGTH];
        random.nextBytes(nonce);
        return nonce;
    }

    private byte[] run(int mode, byte[] nonce, byte[] data, int from) throws GeneralSecurityException {
        if (nonce.length != NONCE_LENGTH) {
            throw new GeneralSecurityException("not an encrypted value");
        }
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        SecretKey secret = new SecretKeySpec(key, "AES");
        cipher.init(mode, secret, new GCMParameterSpec(TAG_BITS, nonce));
        return cipher.doFinal(data, from, data.length - from);
    }
}
