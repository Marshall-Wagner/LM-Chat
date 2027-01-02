package com.lmchat.mobile.sync;

import com.google.zxing.BinaryBitmap;
import com.google.zxing.DecodeHintType;
import com.google.zxing.PlanarYUVLuminanceSource;
import com.google.zxing.ReaderException;
import com.google.zxing.common.HybridBinarizer;
import com.google.zxing.qrcode.QRCodeReader;
import java.nio.ByteBuffer;
import java.util.Map;

/** Finds a QR code in a picture from the camera. */
public final class QrReader {
    private QrReader() {}

    /** Needs only the brightness of the picture. Null if there is no code in it. */
    public static String read(ByteBuffer brightness, int rowLength, int width, int height) {
        byte[] bytes = new byte[rowLength * height];
        // The last row can be shorter than the others.
        brightness.get(bytes, 0, Math.min(bytes.length, brightness.remaining()));
        PlanarYUVLuminanceSource picture = new PlanarYUVLuminanceSource(bytes, rowLength, height, 0, 0, width, height, false);
        try {
            return new QRCodeReader().decode(new BinaryBitmap(new HybridBinarizer(picture)), Map.of(DecodeHintType.TRY_HARDER, true)).getText();
        } catch (ReaderException e) {
            return null;
        }
    }
}
