package com.lmchat.mobile.sync;

import com.lmchat.mobile.crypto.BlockCipher;
import com.lmchat.mobile.crypto.Handshake;
import com.lmchat.mobile.crypto.Hex;
import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.ByteArrayOutputStream;
import java.io.Closeable;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.security.GeneralSecurityException;

/** An encrypted connection to the desktop app. The other side is in sync.rs. */
public final class SyncChannel implements Closeable {
    private static final byte[] START = {'L', 'M', 'C', 'S', 1};
    private static final int LARGEST_MESSAGE = 65535;
    private static final int TAG_LENGTH = 16;
    private static final int CONNECT_MS = 4000;
    private static final int ANSWER_MS = 10_000;
    /** The computer may have a lot to save. */
    private static final int WORK_MS = 120_000;

    private static final int WELCOME = 0;
    private static final int NOT_PAIRED = 1;
    private static final int LOCKED = 2;

    /** The computer is there but does not want to talk. */
    public static final class Refused extends IOException {
        public enum Reason { NOT_PAIRED, LOCKED, NOT_TRUSTED }

        public final Reason reason;

        Refused(Reason reason) {
            super(reason.name());
            this.reason = reason;
        }
    }

    private final Socket socket;
    private final DataInputStream in;
    private final DataOutputStream out;
    private BlockCipher sending;
    private BlockCipher receiving;

    private SyncChannel(Socket socket) throws IOException {
        this.socket = socket;
        in = new DataInputStream(new BufferedInputStream(socket.getInputStream(), 1 << 16));
        out = new DataOutputStream(new BufferedOutputStream(socket.getOutputStream(), 1 << 16));
    }

    /** Connects, and makes sure that the computer has the same key. */
    public static SyncChannel open(String host, int port, String id, byte[] key) throws IOException {
        Socket socket = new Socket();
        try {
            socket.connect(new InetSocketAddress(host, port), CONNECT_MS);
            socket.setTcpNoDelay(true);
            socket.setSoTimeout(ANSWER_MS);
            SyncChannel channel = new SyncChannel(socket);
            channel.shakeHands(id, key);
            socket.setSoTimeout(WORK_MS);
            return channel;
        } catch (IOException | RuntimeException e) {
            socket.close();
            throw e;
        }
    }

    private void shakeHands(String id, byte[] key) throws IOException {
        byte[] name = Hex.decode(id);
        byte[] start = new byte[START.length + name.length];
        System.arraycopy(START, 0, start, 0, START.length);
        System.arraycopy(name, 0, start, START.length, name.length);
        try {
            Handshake handshake = new Handshake(key, start);
            out.write(start);
            writeMessage(handshake.start());
            out.flush();
            switch (in.read()) {
                case WELCOME -> handshake.finish(readMessage());
                case NOT_PAIRED -> throw new Refused(Refused.Reason.NOT_PAIRED);
                case LOCKED -> throw new Refused(Refused.Reason.LOCKED);
                // It hangs up if the key is wrong.
                default -> throw new Refused(Refused.Reason.NOT_TRUSTED);
            }
            sending = handshake.sending();
            receiving = handshake.receiving();
        } catch (GeneralSecurityException e) {
            throw new Refused(Refused.Reason.NOT_TRUSTED);
        }
    }

    private void writeMessage(byte[] message) throws IOException {
        out.writeShort(message.length);
        out.write(message);
    }

    private byte[] readMessage() throws IOException {
        byte[] message = new byte[in.readUnsignedShort()];
        in.readFully(message);
        return message;
    }

    /** What is written here is sent with `flush`. */
    public OutputStream output() {
        return new OutputStream() {
            private final ByteArrayOutputStream block = new ByteArrayOutputStream(LARGEST_MESSAGE);

            @Override
            public void write(int value) throws IOException {
                write(new byte[] {(byte) value}, 0, 1);
            }

            @Override
            public void write(byte[] bytes, int from, int length) throws IOException {
                while (length > 0) {
                    if (block.size() == LARGEST_MESSAGE - TAG_LENGTH) {
                        send();
                    }
                    int fits = Math.min(length, LARGEST_MESSAGE - TAG_LENGTH - block.size());
                    block.write(bytes, from, fits);
                    from += fits;
                    length -= fits;
                }
            }

            private void send() throws IOException {
                try {
                    writeMessage(sending.encrypt(false, block.toByteArray()));
                } catch (GeneralSecurityException e) {
                    throw new IOException(e);
                }
                block.reset();
            }

            @Override
            public void flush() throws IOException {
                if (block.size() > 0) {
                    send();
                }
                out.flush();
            }
        };
    }

    public InputStream input() {
        return new InputStream() {
            private byte[] block = new byte[0];
            private int at = 0;

            @Override
            public int read() throws IOException {
                byte[] one = new byte[1];
                read(one, 0, 1);
                return one[0] & 0xff;
            }

            /** Never returns -1. A connection that ends too early is an error. */
            @Override
            public int read(byte[] buffer, int from, int length) throws IOException {
                if (length == 0) {
                    return 0;
                }
                while (at == block.length) {
                    try {
                        block = receiving.decrypt(false, readMessage());
                    } catch (GeneralSecurityException e) {
                        throw new IOException("the data was changed on the way", e);
                    }
                    at = 0;
                }
                int count = Math.min(length, block.length - at);
                System.arraycopy(block, at, buffer, from, count);
                at += count;
                return count;
            }
        };
    }

    @Override
    public void close() throws IOException {
        socket.close();
    }
}
