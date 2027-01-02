package com.lmchat.mobile.crypto;

import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.Arrays;
import org.bouncycastle.crypto.digests.SHA256Digest;
import org.bouncycastle.crypto.generators.Argon2BytesGenerator;
import org.bouncycastle.crypto.generators.HKDFBytesGenerator;
import org.bouncycastle.crypto.params.Argon2Parameters;
import org.bouncycastle.crypto.params.HKDFParameters;

/**
 * Everything that is made from a passphrase. Argon2id makes guessing slow, then HKDF splits the
 * result into two unrelated values: the encryption key, which is never saved, and the verifier,
 * which is, to check the passphrase with. All settings are the same as in the desktop app.
 */
public final class VaultKeys {
    private static final int MEMORY_KIB = 19 * 1024;
    private static final int ITERATIONS = 2;
    private static final int PARALLELISM = 1;
    private static final int SALT_LENGTH = 16;
    private static final String KEY_INFO = "lmchat-encryption-key-v1";
    private static final String VERIFIER_INFO = "lmchat-verifier-v2";
    private static final String BACKUP_INFO = "lmchat-backup-key-v1";

    /** How many digits the code for backups has */
    public static final int CODE_LENGTH = 30;

    private final SecretBox box;
    private final byte[] verifier;

    private VaultKeys(SecretBox box, byte[] verifier) {
        this.box = box;
        this.verifier = verifier;
    }

    /** Takes a moment on purpose, so call it in the background. */
    public static VaultKeys derive(String passphrase, byte[] salt) {
        byte[] stretched = stretch(passphrase, salt);
        try {
            return new VaultKeys(new SecretBox(expand(stretched, KEY_INFO)), expand(stretched, VERIFIER_INFO));
        } finally {
            Arrays.fill(stretched, (byte) 0);
        }
    }

    /** The key for one backup file. Every file has its own salt and so its own key. */
    static byte[] backupKey(String code, byte[] salt) {
        byte[] stretched = stretch(code, salt);
        try {
            return expand(stretched, BACKUP_INFO);
        } finally {
            Arrays.fill(stretched, (byte) 0);
        }
    }

    /** A new code for backups, about as hard to guess as a 100-bit key */
    public static String newBackupCode() {
        SecureRandom random = new SecureRandom();
        StringBuilder code = new StringBuilder();
        for (int i = 0; i < CODE_LENGTH; i++) {
            code.append(random.nextInt(10));
        }
        return code.toString();
    }

    private static byte[] stretch(String passphrase, byte[] salt) {
        Argon2Parameters parameters = new Argon2Parameters.Builder(Argon2Parameters.ARGON2_id)
                .withVersion(Argon2Parameters.ARGON2_VERSION_13)
                .withMemoryAsKB(MEMORY_KIB)
                .withIterations(ITERATIONS)
                .withParallelism(PARALLELISM)
                .withSalt(salt)
                .build();
        Argon2BytesGenerator argon2 = new Argon2BytesGenerator();
        argon2.init(parameters);
        byte[] typed = passphrase.getBytes(StandardCharsets.UTF_8);
        byte[] stretched = new byte[32];
        try {
            argon2.generateBytes(typed, stretched);
            return stretched;
        } finally {
            Arrays.fill(typed, (byte) 0);
        }
    }

    public static byte[] newSalt() {
        byte[] salt = new byte[SALT_LENGTH];
        new SecureRandom().nextBytes(salt);
        return salt;
    }

    public SecretBox box() {
        return box;
    }

    /** Safe to save: it gives away neither the passphrase nor the encryption key. */
    public byte[] verifier() {
        return verifier.clone();
    }

    /** Whether this was the right passphrase. Takes the same time wherever a difference is. */
    public boolean matches(byte[] savedVerifier) {
        return MessageDigest.isEqual(verifier, savedVerifier);
    }

    /** Makes a key for one purpose out of a secret. */
    public static byte[] expand(byte[] secret, String info) {
        HKDFBytesGenerator hkdf = new HKDFBytesGenerator(new SHA256Digest());
        hkdf.init(new HKDFParameters(secret, null, info.getBytes(StandardCharsets.UTF_8)));
        byte[] out = new byte[32];
        hkdf.generateBytes(out, 0, out.length);
        return out;
    }
}
