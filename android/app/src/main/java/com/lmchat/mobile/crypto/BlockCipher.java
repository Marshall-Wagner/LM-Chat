package com.lmchat.mobile.crypto;

import java.nio.ByteBuffer;
import java.security.GeneralSecurityException;
import javax.crypto.Cipher;
import javax.crypto.spec.GCMParameterSpec;
import javax.crypto.spec.SecretKeySpec;

/**
 * AES-256-GCM for a row of blocks, with a key that is used for nothing else. The number of a block
 * is its nonce, so blocks can't change places, be repeated or be left out without being noticed.
 * Backups and the connection to the desktop app both need this. One object is for one direction.
 */
public final class BlockCipher {
    private final SecretKeySpec key;
    private long number = 0;

    public BlockCipher(byte[] key) {
        if (key.length != 32) {
            throw new IllegalArgumentException("the key must have 32 bytes");
        }
        this.key = new SecretKeySpec(key, "AES");
    }

    public boolean isFirst() {
        return number == 0;
    }

    public byte[] encrypt(boolean isLast, byte[] block) throws GeneralSecurityException {
        return run(Cipher.ENCRYPT_MODE, isLast, null, block);
    }

    public byte[] decrypt(boolean isLast, byte[] block) throws GeneralSecurityException {
        return run(Cipher.DECRYPT_MODE, isLast, null, block);
    }

    /** With data that is not encrypted, but must be the same on the other side */
    byte[] encryptWith(byte[] extra, byte[] block) throws GeneralSecurityException {
        return run(Cipher.ENCRYPT_MODE, false, extra, block);
    }

    byte[] decryptWith(byte[] extra, byte[] block) throws GeneralSecurityException {
        return run(Cipher.DECRYPT_MODE, false, extra, block);
    }

    private byte[] run(int mode, boolean isLast, byte[] extra, byte[] block) throws GeneralSecurityException {
        byte[] nonce = ByteBuffer.allocate(12).putInt(isLast ? 1 : 0).putLong(number).array();
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(mode, key, new GCMParameterSpec(128, nonce));
        if (extra != null) {
            cipher.updateAAD(extra);
        }
        byte[] result = cipher.doFinal(block);
        number++;
        return result;
    }
}
