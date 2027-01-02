package com.lmchat.mobile.ui

import android.util.Size
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.lmchat.mobile.sync.QrReader
import java.util.concurrent.Executors
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch

/** What the camera sees, and the text of every QR code in it. Pictures are only looked at, never saved or sent. */
@Composable
fun Scanner(modifier: Modifier, onText: (String) -> Unit, onProblem: () -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val found by rememberUpdatedState(onText)
    val failed by rememberUpdatedState(onProblem)
    var request by remember { mutableStateOf<SurfaceRequest?>(null) }

    LaunchedEffect(owner) {
        val worker = Executors.newSingleThreadExecutor()
        try {
            val cameras = ProcessCameraProvider.awaitInstance(context)
            val preview = Preview.Builder().build().apply { setSurfaceProvider { request = it } }
            val size = ResolutionSelector.Builder().setResolutionStrategy(ResolutionStrategy(Size(1280, 720), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)).build()
            val pictures = ImageAnalysis.Builder().setResolutionSelector(size).build()
            pictures.setAnalyzer(worker) { picture ->
                val text = picture.use { QrReader.read(it.planes[0].buffer, it.planes[0].rowStride, it.width, it.height) }
                if (text != null) launch { found(text) }
            }
            val camera = if (cameras.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) CameraSelector.DEFAULT_BACK_CAMERA else CameraSelector.DEFAULT_FRONT_CAMERA
            cameras.bindToLifecycle(owner, camera, preview, pictures)
            try {
                awaitCancellation()
            } finally {
                cameras.unbind(preview, pictures)
            }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            // There is no camera, or it does not work.
            failed()
        } finally {
            worker.shutdown()
        }
    }
    Box(modifier.clipToBounds()) { request?.let { CameraXViewfinder(it, Modifier.fillMaxSize()) } }
}
