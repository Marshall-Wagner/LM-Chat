package com.lmchat.mobile

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.media.ExifInterface
import android.net.Uri
import androidx.test.platform.app.InstrumentationRegistry
import com.lmchat.mobile.chat.Pictures
import com.lmchat.mobile.data.Problem
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PicturesTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val file = File(context.cacheDir, "picture")

    @After
    fun clean() {
        file.delete()
    }

    private fun save(width: Int, height: Int, color: Int, format: Bitmap.CompressFormat) {
        val picture = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).apply { eraseColor(color) }
        file.outputStream().use { picture.compress(format, 90, it) }
    }

    @Test
    fun photosLoseTheirPlaceAndGetSmaller() = runBlocking {
        save(4000, 3000, Color.RED, Bitmap.CompressFormat.JPEG)
        ExifInterface(file.path).apply {
            setAttribute(ExifInterface.TAG_GPS_LATITUDE, "48/1,51/1,0/1")
            setAttribute(ExifInterface.TAG_GPS_LATITUDE_REF, "N")
            saveAttributes()
        }
        assertNotNull(ExifInterface(file.path).getAttribute(ExifInterface.TAG_GPS_LATITUDE))

        val result = Pictures.load(context, Uri.fromFile(file))
        val picture = BitmapFactory.decodeByteArray(result, 0, result.size)
        assertEquals(1568 to 1176, picture.width to picture.height)
        assertNull(ExifInterface(result.inputStream()).getAttribute(ExifInterface.TAG_GPS_LATITUDE))
        assertNotNull(Pictures.preview(result))
    }

    @Test
    fun transparentPartsBecomeWhite() = runBlocking {
        save(40, 20, Color.TRANSPARENT, Bitmap.CompressFormat.PNG)
        val result = Pictures.load(context, Uri.fromFile(file))
        val picture = BitmapFactory.decodeByteArray(result, 0, result.size)
        assertEquals(40 to 20, picture.width to picture.height)
        assertEquals(Color.WHITE, picture.getPixel(5, 5))
    }

    @Test
    fun otherFilesAreNoPictures() = runBlocking {
        file.writeText("This is not a picture.")
        try {
            Pictures.load(context, Uri.fromFile(file))
            error("there should be a problem")
        } catch (e: Problem) {
            assertTrue(e.message!!.startsWith("This picture could not be opened"))
        }
        assertNull(Pictures.preview(file.readBytes()))
    }
}
