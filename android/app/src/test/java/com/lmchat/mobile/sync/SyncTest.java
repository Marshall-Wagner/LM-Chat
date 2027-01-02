package com.lmchat.mobile.sync;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;

import com.google.zxing.BarcodeFormat;
import com.google.zxing.WriterException;
import com.google.zxing.common.BitMatrix;
import com.google.zxing.qrcode.QRCodeWriter;
import com.lmchat.mobile.crypto.Hex;
import com.lmchat.mobile.crypto.VaultKeys;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.List;
import kotlin.Pair;
import org.junit.Test;

public class SyncTest {
    /** The desktop app has the same one in a test, for 192.168.1.20:47113 and the secret "0123456789". */
    private static final String CODE = "R2M0255R14R32CHK6GTKCDSR74G0";

    @Test
    public void readsTheCodeOfTheDesktopApp() {
        for (String text : new String[] {CODE, "LMCHAT:" + CODE, " r2m0 255r 14r3 2chk 6gtk cdsr 74g0 ", CODE.replace('0', 'O').replace('1', 'l')}) {
            PairingCode code = PairingCode.read(text);
            assertNotNull(text, code);
            assertEquals(List.of("192.168.1.20"), code.hosts);
            assertEquals(47113, code.port);
            byte[] secret = "0123456789".getBytes(StandardCharsets.US_ASCII);
            assertEquals(Hex.encode(VaultKeys.expand(secret, "lmchat-pairing-id-v1")).substring(0, 32), code.id);
            assertEquals(Hex.encode(VaultKeys.expand(secret, "lmchat-pairing-key-v1")), Hex.encode(code.key));
        }
        assertEquals(List.of("192.168.1.20", "10.0.0.5"), PairingCode.read("LMCHAT:" + CODE + "/10.0.0.5/evil.example").hosts);
    }

    @Test
    public void noticesTypingErrors() {
        for (int i = 0; i < CODE.length(); i++) {
            char other = CODE.charAt(i) == '7' ? '8' : '7';
            assertNull("at " + i, PairingCode.read(CODE.substring(0, i) + other + CODE.substring(i + 1)));
        }
        for (String text : new String[] {"", "LMCHAT:", "https://example.com", CODE.substring(1), CODE + "0", CODE.replace('G', 'U')}) {
            assertNull(text, PairingCode.read(text));
        }
    }

    /** As a camera would see it: not in the middle, with a gray background and rows that are longer than the picture. */
    @Test
    public void findsACodeInAPicture() throws WriterException {
        String text = "LMCHAT:" + CODE + "/10.0.0.5/172.20.0.1";
        BitMatrix code = new QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 300, 300);
        int width = 640;
        int height = 480;
        int rowLength = 704;
        byte[] brightness = new byte[rowLength * height - 20];
        Arrays.fill(brightness, (byte) 120);
        for (int y = 0; y < 300; y++) {
            for (int x = 0; x < 300; x++) {
                brightness[(y + 100) * rowLength + x + 250] = (byte) (code.get(x, y) ? 40 : 210);
            }
        }
        assertEquals(text, QrReader.read(ByteBuffer.wrap(brightness), rowLength, width, height));
        assertNull(QrReader.read(ByteBuffer.wrap(new byte[rowLength * height]), rowLength, width, height));
    }

    @Test
    public void findsAComputerThatMoved() throws Exception {
        String id = "ab".repeat(16);
        try (DatagramSocket computer = new DatagramSocket(0, InetAddress.getLoopbackAddress())) {
            Thread answers = new Thread(() -> {
                try {
                    DatagramPacket question = new DatagramPacket(new byte[64], 64);
                    computer.receive(question);
                    byte[] id16 = Arrays.copyOfRange(question.getData(), 5, question.getLength());
                    byte[] right = ByteBuffer.allocate(23).put("LMCA\u0001".getBytes(StandardCharsets.US_ASCII)).put(id16).putShort((short) 47115).array();
                    byte[] wrong = right.clone();
                    wrong[10] ^= 1;
                    for (byte[] answer : new byte[][] {"hello".getBytes(StandardCharsets.US_ASCII), wrong, right}) {
                        computer.send(new DatagramPacket(answer, answer.length, question.getSocketAddress()));
                    }
                } catch (java.io.IOException e) {
                    throw new AssertionError(e);
                }
            });
            answers.start();
            assertEquals(new Pair<>("127.0.0.1", 47115), Finder.find(id, List.of("127.0.0.1"), computer.getLocalPort()));
            answers.join();
            assertNull("nobody answers", Finder.find(id, List.of("127.0.0.1"), computer.getLocalPort()));
        }
    }
}
