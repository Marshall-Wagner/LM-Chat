package com.lmchat.mobile.crypto;

import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.Arrays;
import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;
import org.bouncycastle.math.ec.rfc7748.X25519;

/**
 * The phone's side of a Noise handshake, Noise_NNpsk0_25519_AESGCM_SHA256, as described at
 * noiseprotocol.org. Both sides prove that they have the same key, and agree on new keys that only
 * this connection uses. The names in here are those of the description.
 */
public final class Handshake {
    private static final String NAME = "Noise_NNpsk0_25519_AESGCM_SHA256";
    private static final int TAG_LENGTH = 16;

    private byte[] chainingKey;
    private byte[] hash;
    private BlockCipher cipher;
    private final byte[] privateKey = new byte[X25519.SCALAR_SIZE];

    private BlockCipher sending;
    private BlockCipher receiving;

    public Handshake(byte[] sharedKey, byte[] prologue) throws GeneralSecurityException {
        this(sharedKey, prologue, randomKey());
    }

    /** With a given private key, for tests with known results */
    Handshake(byte[] sharedKey, byte[] prologue, byte[] privateKey) throws GeneralSecurityException {
        System.arraycopy(privateKey, 0, this.privateKey, 0, this.privateKey.length);
        hash = NAME.getBytes(StandardCharsets.US_ASCII); // it has exactly 32 bytes
        chainingKey = hash;
        mixHash(prologue);
        mixKeyAndHash(sharedKey);
    }

    /** The first message, for the computer */
    public byte[] start() throws GeneralSecurityException {
        byte[] publicKey = new byte[X25519.POINT_SIZE];
        X25519.scalarMultBase(privateKey, 0, publicKey, 0);
        mixHash(publicKey);
        mixKey(publicKey);
        return join(publicKey, encryptAndHash(new byte[0]));
    }

    /** Reads the answer. After that, the two ciphers are ready. */
    public void finish(byte[] answer) throws GeneralSecurityException {
        if (answer.length != X25519.POINT_SIZE + TAG_LENGTH) {
            throw new GeneralSecurityException("the answer has the wrong length");
        }
        byte[] theirKey = Arrays.copyOf(answer, X25519.POINT_SIZE);
        mixHash(theirKey);
        mixKey(theirKey);
        byte[] agreed = new byte[X25519.POINT_SIZE];
        if (!X25519.calculateAgreement(privateKey, 0, theirKey, 0, agreed, 0)) {
            throw new GeneralSecurityException("the other side sent a key that can't be used");
        }
        mixKey(agreed);
        decryptAndHash(Arrays.copyOfRange(answer, X25519.POINT_SIZE, answer.length));
        byte[][] keys = derive(new byte[0], 2);
        sending = new BlockCipher(keys[0]);
        receiving = new BlockCipher(keys[1]);
        Arrays.fill(privateKey, (byte) 0);
        Arrays.fill(agreed, (byte) 0);
    }

    public BlockCipher sending() {
        return sending;
    }

    public BlockCipher receiving() {
        return receiving;
    }

    private void mixKey(byte[] input) throws GeneralSecurityException {
        byte[][] keys = derive(input, 2);
        chainingKey = keys[0];
        cipher = new BlockCipher(keys[1]);
    }

    private void mixKeyAndHash(byte[] input) throws GeneralSecurityException {
        byte[][] keys = derive(input, 3);
        chainingKey = keys[0];
        mixHash(keys[1]);
        cipher = new BlockCipher(keys[2]);
    }

    private void mixHash(byte[] data) throws GeneralSecurityException {
        MessageDigest sha256 = MessageDigest.getInstance("SHA-256");
        sha256.update(hash);
        hash = sha256.digest(data);
    }

    private byte[] encryptAndHash(byte[] text) throws GeneralSecurityException {
        byte[] sealed = cipher.encryptWith(hash, text);
        mixHash(sealed);
        return sealed;
    }

    private void decryptAndHash(byte[] sealed) throws GeneralSecurityException {
        cipher.decryptWith(hash, sealed);
        mixHash(sealed);
    }

    /** HKDF as Noise uses it */
    private byte[][] derive(byte[] input, int count) throws GeneralSecurityException {
        byte[] secret = hmac(chainingKey, input);
        byte[][] keys = new byte[count][];
        byte[] last = new byte[0];
        for (int i = 0; i < count; i++) {
            last = hmac(secret, join(last, new byte[] {(byte) (i + 1)}));
            keys[i] = last;
        }
        return keys;
    }

    private static byte[] hmac(byte[] key, byte[] data) throws GeneralSecurityException {
        Mac mac = Mac.getInstance("HmacSHA256");
        mac.init(new SecretKeySpec(key, "HmacSHA256"));
        return mac.doFinal(data);
    }

    private static byte[] join(byte[] first, byte[] second) {
        byte[] both = Arrays.copyOf(first, first.length + second.length);
        System.arraycopy(second, 0, both, first.length, second.length);
        return both;
    }

    private static byte[] randomKey() {
        byte[] key = new byte[X25519.SCALAR_SIZE];
        X25519.generatePrivateKey(new SecureRandom(), key);
        return key;
    }
}
