package com.lmchat.mobile.crypto;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import com.lmchat.mobile.crypto.SealedFile.Unusable;
import com.lmchat.mobile.crypto.SealedFile.Unusable.Kind;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.util.Arrays;
import java.util.Locale;
import org.junit.Test;

/** Backup files, and the start of a connection to the desktop app. */
public class SealedTest {
    private static final String CODE = "012345678901234567890123456789";
    private static final int START = 14 + 16;
    private static final int BLOCK = 64 * 1024;

    /** Made by the Rust code of the desktop app, with two records in it. */
    private static final String FROM_DESKTOP =
            "4c4d434841544241434b5550310ab2e19dacce36c32a679bd4fb5971e8fc0100000114d965c57162114fd20ba6e0354314de76dbad7bfb6fc9d8dc07"
            + "0e32119f5f5bbfdb56f337a20b9782eabfbc102c61fde1ceedb4a0449495e798eec0b967943374d224e2e17abd24edb52fb6cfaa7675994658a61e10"
            + "ff24802d12c29467a5a4376f554cb2ac3d5809be3f529daa1110e05637e042d92898c72588aaee18b2d65e23c63c44fef5d10dd0c001de3a6a956e7d"
            + "215a901cbc6cb6c532e10603ede8f9415ede8c3da20ba51f8805ec58e95cd9e799594e963325265a01c403be7fa13bc9f79110c087589287133780cb"
            + "f3a1a45fbc9513f8d1fa69b3e440356e1eba61e0c14a4941f94ae220d36bb84a3209304b16e09b1272e1a568c543ea970e194e6366fdaca17c0ee2bd"
            + "ec823bb3dcae813707f62f";

    private static byte[] seal(byte[] data) throws IOException {
        ByteArrayOutputStream file = new ByteArrayOutputStream();
        SealedFile.Writer writer = new SealedFile.Writer(file, CODE);
        writer.write(data);
        writer.finish();
        return file.toByteArray();
    }

    private static byte[] open(byte[] file, String code) throws IOException {
        return new SealedFile.Reader(new ByteArrayInputStream(file), code).readAllBytes();
    }

    private static Kind problem(byte[] file, String code) {
        return assertThrows(Unusable.class, () -> open(file, code)).kind;
    }

    @Test
    public void readsFilesOfTheDesktopApp() throws IOException {
        String records = new String(open(Hex.decode(FROM_DESKTOP), CODE), StandardCharsets.UTF_8);
        assertEquals("{\"t\":\"head\",\"version\":1,\"app\":\"Windows\",\"device\":\"PC\",\"created_at\":1700000000000}", records.substring(4, records.indexOf('}') + 1));
        assertTrue(records.contains("\"source\":\"Gr\u00fcn \ud83c\udf3f\""));
        assertEquals(Kind.WRONG_CODE, problem(Hex.decode(FROM_DESKTOP), CODE.replace('9', '8')));
    }

    @Test
    public void whatGoesInComesOut() throws IOException {
        for (int length : new int[] {0, 1, BLOCK - 1, BLOCK, BLOCK + 1, 3 * BLOCK + 5}) {
            byte[] data = new byte[length];
            for (int i = 0; i < length; i++) {
                data[i] = (byte) (i % 251);
            }
            assertArrayEquals("" + length, data, open(seal(data), CODE));
        }
        assertNotEquals(Hex.encode(seal(new byte[1])), Hex.encode(seal(new byte[1])));
    }

    @Test
    public void everyKindOfDamageIsNoticed() throws IOException {
        byte[] file = seal(new byte[2 * BLOCK + 100]);
        int block = 5 + BLOCK + 16;
        for (byte[] other : new byte[][] {{}, "short".getBytes(StandardCharsets.US_ASCII), new byte[200]}) {
            assertEquals(Kind.NOT_A_BACKUP, problem(other, CODE));
        }
        for (int length : new int[] {START, START + 3, START + block - 1, START + block, START + 2 * block, file.length - 1}) {
            assertEquals("" + length, Kind.DAMAGED, problem(Arrays.copyOf(file, length), CODE));
        }
        assertEquals(Kind.DAMAGED, problem(Arrays.copyOf(file, file.length + 1), CODE));
        byte[] changed = file.clone();
        changed[START + block + 50] ^= 1;
        assertEquals(Kind.DAMAGED, problem(changed, CODE));
        // A block in the middle that claims to be the last one
        byte[] shorter = Arrays.copyOf(file, START + 2 * block);
        shorter[START + block] = 1;
        assertEquals(Kind.DAMAGED, problem(shorter, CODE));
        // The first two blocks in the other order
        byte[] swapped = file.clone();
        System.arraycopy(file, START + block, swapped, START, block);
        System.arraycopy(file, START, swapped, START + block, block);
        assertEquals(Kind.WRONG_CODE, problem(swapped, CODE));
    }

    /** What the other side says comes from snow, the library that the desktop app uses. */
    @Test
    public void shakesHandsWithTheDesktopApp() throws GeneralSecurityException {
        byte[] key = new byte[32];
        byte[] own = new byte[32];
        Arrays.fill(key, (byte) 7);
        Arrays.fill(own, (byte) 1);
        byte[] start = Hex.decode("4c4d435301" + "ab".repeat(16));
        String answer = "ce8d3ad1ccb633ec7b70c17814a5c76ecd029685050d344745ba05870e587d59f5e37d6417991d249e104bf65136dbd1";

        Handshake handshake = new Handshake(key, start, own);
        assertEquals("a4e09292b651c278b9772c569f5fa9bb13d906b46ab68c9df9dc2b4409f8a2093fda63b945fddb52ccf956aad9c10df1", Hex.encode(handshake.start()));
        handshake.finish(Hex.decode(answer));
        String[][] both = {
            {"one", "0906d0e6dd0515d9e61b0f8fb2377dad598ab5", "af36a7398facf1183369800f68645b567d5d3b"},
            {"two", "e667bab7cfe6d1d1a1ebbd38318b8d7b012c1e", "3882af4512031779fa1b9ba57a9b2280dbaa77"},
        };
        for (String[] text : both) {
            byte[] bytes = text[0].getBytes(StandardCharsets.US_ASCII);
            assertEquals(text[1], Hex.encode(handshake.sending().encrypt(false, bytes)));
            assertEquals(text[0].toUpperCase(Locale.ROOT), new String(handshake.receiving().decrypt(false, Hex.decode(text[2])), StandardCharsets.US_ASCII));
        }
        assertThrows("nothing can be sent twice", GeneralSecurityException.class, () -> handshake.receiving().decrypt(false, Hex.decode(both[0][2])));

        // Another key, another start, and an answer that was changed
        Handshake stranger = new Handshake(own, start, own);
        stranger.start();
        assertThrows(GeneralSecurityException.class, () -> stranger.finish(Hex.decode(answer)));
        Handshake other = new Handshake(key, new byte[21], own);
        other.start();
        assertThrows(GeneralSecurityException.class, () -> other.finish(Hex.decode(answer)));
        for (String bad : new String[] {"", answer.substring(2), "00".repeat(32) + answer.substring(64), answer.replace("dbd1", "dbd2")}) {
            Handshake again = new Handshake(key, start, own);
            again.start();
            assertThrows(bad, GeneralSecurityException.class, () -> again.finish(Hex.decode(bad)));
        }
    }
}
