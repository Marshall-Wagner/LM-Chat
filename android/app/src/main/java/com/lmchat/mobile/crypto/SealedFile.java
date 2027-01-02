package com.lmchat.mobile.crypto;

import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.util.Arrays;

/**
 * The outside of a backup file: encrypted blocks that are written and read one after the other, so
 * that a large backup doesn't have to fit into memory. The desktop app uses the same format, which
 * is described in sealed.rs.
 */
public final class SealedFile {
    private static final byte[] MAGIC = "LMCHATBACKUP1\n".getBytes(StandardCharsets.US_ASCII);
    private static final int SALT_LENGTH = 16;
    private static final int TAG_LENGTH = 16;
    private static final int BLOCK_LENGTH = 64 * 1024;

    private SealedFile() {}

    /** The file can't be used. What is wrong is in the kind, for a message to the user. */
    public static final class Unusable extends IOException {
        public enum Kind { NOT_A_BACKUP, WRONG_CODE, DAMAGED }

        public final Kind kind;

        Unusable(Kind kind) {
            super(kind.name());
            this.kind = kind;
        }
    }

    /** Encrypts what is written to it. Without `finish`, the file counts as incomplete. */
    public static final class Writer extends OutputStream {
        private final DataOutputStream out;
        private final BlockCipher cipher;
        private final ByteArrayOutputStream block = new ByteArrayOutputStream(BLOCK_LENGTH);

        public Writer(OutputStream out, String code) throws IOException {
            this.out = new DataOutputStream(out);
            byte[] salt = VaultKeys.newSalt();
            this.out.write(MAGIC);
            this.out.write(salt);
            cipher = new BlockCipher(VaultKeys.backupKey(code, salt));
        }

        @Override
        public void write(int value) throws IOException {
            write(new byte[] {(byte) value}, 0, 1);
        }

        @Override
        public void write(byte[] bytes, int from, int length) throws IOException {
            while (length > 0) {
                if (block.size() == BLOCK_LENGTH) {
                    writeBlock(false);
                }
                int fits = Math.min(length, BLOCK_LENGTH - block.size());
                block.write(bytes, from, fits);
                from += fits;
                length -= fits;
            }
        }

        private void writeBlock(boolean isLast) throws IOException {
            byte[] sealed;
            try {
                sealed = cipher.encrypt(isLast, block.toByteArray());
            } catch (GeneralSecurityException e) {
                throw new IOException(e);
            }
            out.writeByte(isLast ? 1 : 0);
            out.writeInt(sealed.length);
            out.write(sealed);
            block.reset();
        }

        public void finish() throws IOException {
            writeBlock(true);
            out.flush();
        }

        @Override
        public void close() throws IOException {
            out.close();
        }
    }

    /** Decrypts what is read from it and throws `Unusable` if anything was changed or is missing. */
    public static final class Reader extends InputStream {
        private final DataInputStream in;
        private final BlockCipher cipher;
        private byte[] block = new byte[0];
        private int at = 0;
        private boolean isLast = false;

        public Reader(InputStream in, String code) throws IOException {
            this.in = new DataInputStream(in);
            byte[] magic = new byte[MAGIC.length];
            byte[] salt = new byte[SALT_LENGTH];
            try {
                this.in.readFully(magic);
                this.in.readFully(salt);
            } catch (EOFException e) {
                throw new Unusable(Unusable.Kind.NOT_A_BACKUP);
            }
            if (!Arrays.equals(magic, MAGIC)) {
                throw new Unusable(Unusable.Kind.NOT_A_BACKUP);
            }
            cipher = new BlockCipher(VaultKeys.backupKey(code, salt));
        }

        private void readBlock() throws IOException {
            byte[] sealed;
            try {
                int mark = in.readUnsignedByte();
                int length = in.readInt();
                if (mark > 1 || length < TAG_LENGTH || length > BLOCK_LENGTH + TAG_LENGTH) {
                    throw new Unusable(Unusable.Kind.DAMAGED);
                }
                isLast = mark == 1;
                sealed = new byte[length];
                in.readFully(sealed);
            } catch (EOFException e) {
                throw new Unusable(Unusable.Kind.DAMAGED);
            }
            boolean isFirst = cipher.isFirst();
            try {
                block = cipher.decrypt(isLast, sealed);
            } catch (GeneralSecurityException e) {
                throw new Unusable(isFirst ? Unusable.Kind.WRONG_CODE : Unusable.Kind.DAMAGED);
            }
            at = 0;
            // Nothing may follow.
            if (isLast && in.read() != -1) {
                throw new Unusable(Unusable.Kind.DAMAGED);
            }
        }

        @Override
        public int read() throws IOException {
            byte[] one = new byte[1];
            return read(one, 0, 1) == -1 ? -1 : one[0] & 0xff;
        }

        @Override
        public int read(byte[] buffer, int from, int length) throws IOException {
            if (length == 0) {
                return 0;
            }
            while (at == block.length) {
                if (isLast) {
                    return -1;
                }
                readBlock();
            }
            int count = Math.min(length, block.length - at);
            System.arraycopy(block, at, buffer, from, count);
            at += count;
            return count;
        }

        @Override
        public void close() throws IOException {
            in.close();
        }
    }
}
