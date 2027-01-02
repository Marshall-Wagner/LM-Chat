package com.lmchat.mobile.chat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ImageDecoder
import android.net.Uri
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.lmchat.mobile.data.Problem
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Gets pictures ready for a model. */
object Pictures {
    /** More than this doesn't help models, they make pictures smaller themselves. */
    private const val LONGEST_SIDE = 1568
    private const val LARGEST_FILE = 1_500_000

    /** The picture as a JPEG file, without the place and time that photos carry. */
    suspend fun load(context: Context, uri: Uri): ByteArray = withContext(Dispatchers.IO) {
        try {
            prepare(ImageDecoder.createSource(context.contentResolver, uri))
        } catch (_: IOException) {
            throw Problem("This picture could not be opened.")
        } catch (_: SecurityException) {
            throw Problem("This picture could not be opened.")
        }
    }

    /** Pictures from the computer can be larger than a phone should carry around. */
    fun smaller(file: ByteArray): ByteArray = if (file.size <= LARGEST_FILE) file else try {
        prepare(ImageDecoder.createSource(ByteBuffer.wrap(file)))
    } catch (_: IOException) {
        file
    }

    private fun prepare(source: ImageDecoder.Source): ByteArray {
        val picture = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            val longest = maxOf(info.size.width, info.size.height)
            if (longest > LONGEST_SIDE) {
                val scale = LONGEST_SIDE.toFloat() / longest
                decoder.setTargetSize((info.size.width * scale).toInt().coerceAtLeast(1), (info.size.height * scale).toInt().coerceAtLeast(1))
            }
        }
        return jpeg(if (picture.hasAlpha()) onWhite(picture) else picture)
    }

    /** For the screen. Null if it can't be read. */
    suspend fun preview(file: ByteArray): ImageBitmap? = withContext(Dispatchers.Default) {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(file, 0, file.size, size)
        var smaller = 1
        while (minOf(size.outWidth, size.outHeight) / (smaller * 2) >= 400) smaller *= 2
        BitmapFactory.decodeByteArray(file, 0, file.size, BitmapFactory.Options().apply { inSampleSize = smaller })?.asImageBitmap()
    }

    /** JPEG has no transparency, and would show black there. */
    private fun onWhite(picture: Bitmap): Bitmap {
        val result = Bitmap.createBitmap(picture.width, picture.height, Bitmap.Config.ARGB_8888)
        Canvas(result).apply {
            drawColor(Color.WHITE)
            drawBitmap(picture, 0f, 0f, null)
        }
        return result
    }

    private fun jpeg(picture: Bitmap): ByteArray {
        var quality = 90
        while (true) {
            val file = ByteArrayOutputStream()
            picture.compress(Bitmap.CompressFormat.JPEG, quality, file)
            if (file.size() <= LARGEST_FILE || quality <= 30) return file.toByteArray()
            quality -= 15
        }
    }
}
