package com.lmchat.mobile.sync;

import com.lmchat.mobile.crypto.Hex;
import com.lmchat.mobile.crypto.VaultKeys;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.regex.Pattern;

/**
 * What the desktop app shows for pairing, as a QR code or to type: its address and a secret that
 * works once. Made in sync.rs.
 */
public final class PairingCode {
    public static final int LENGTH = 28;
    private static final String ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    private static final String MARK = "LMCHAT:";
    private static final Pattern IPV4 = Pattern.compile("\\d{1,3}(\\.\\d{1,3}){3}");

    /** Addresses of the computer. The most likely one comes first. */
    public final List<String> hosts;
    public final int port;
    /** 32 hex digits that tell the computer which key is meant */
    public final String id;
    public final byte[] key;

    private PairingCode(List<String> hosts, int port, byte[] secret) {
        this.hosts = hosts;
        this.port = port;
        id = Hex.encode(Arrays.copyOf(VaultKeys.expand(secret, "lmchat-pairing-id-v1"), 16));
        key = VaultKeys.expand(secret, "lmchat-pairing-key-v1");
    }

    /** Null if it is not such a code, or has a typing error. */
    public static PairingCode read(String text) {
        String code = text.trim().toUpperCase(Locale.ROOT);
        String[] parts = (code.startsWith(MARK) ? code.substring(MARK.length()) : code).split("/");
        byte[] bytes = decode(parts[0].replaceAll("[\\s-]", "").replace('O', '0').replace('I', '1').replace('L', '1'));
        if (bytes == null || bytes[16] != sha256(Arrays.copyOf(bytes, 16))[0]) {
            return null;
        }
        List<String> hosts = new ArrayList<>();
        hosts.add((bytes[0] & 0xff) + "." + (bytes[1] & 0xff) + "." + (bytes[2] & 0xff) + "." + (bytes[3] & 0xff));
        for (int i = 1; i < parts.length && i < 6; i++) {
            if (IPV4.matcher(parts[i]).matches()) {
                hosts.add(parts[i]);
            }
        }
        int port = (bytes[4] & 0xff) << 8 | bytes[5] & 0xff;
        return new PairingCode(hosts, port, Arrays.copyOfRange(bytes, 6, 16));
    }

    /** Five bits per character. Null if the length or a character is wrong. */
    private static byte[] decode(String code) {
        if (code.length() != LENGTH) {
            return null;
        }
        byte[] bytes = new byte[LENGTH * 5 / 8];
        int bits = 0;
        int count = 0;
        int at = 0;
        for (char character : code.toCharArray()) {
            int value = ALPHABET.indexOf(character);
            if (value < 0) {
                return null;
            }
            bits = bits << 5 | value;
            count += 5;
            if (count >= 8) {
                count -= 8;
                bytes[at++] = (byte) (bits >> count);
            }
        }
        // The last character has some bits too many, which are never set.
        return (bits & (1 << count) - 1) == 0 ? bytes : null;
    }

    private static byte[] sha256(byte[] bytes) {
        try {
            return MessageDigest.getInstance("SHA-256").digest(bytes);
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException(e); // every Android has it
        }
    }
}
