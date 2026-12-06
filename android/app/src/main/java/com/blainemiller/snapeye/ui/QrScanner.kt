package com.blainemiller.snapeye.ui

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.blainemiller.snapeye.R
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.ContextCompat
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.NotFoundException
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import java.util.concurrent.Executors

/** Reads a QR code from raw luminance (the Y plane of a camera frame). Pure, so it is unit tested. */
object QrDecoder {
    private val hints = mapOf(DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE), DecodeHintType.TRY_HARDER to true)

    fun decode(y: ByteArray, width: Int, height: Int): String? = try {
        val src = PlanarYUVLuminanceSource(y, width, height, 0, 0, width, height, false)
        MultiFormatReader().apply { setHints(hints) }.decodeWithState(BinaryBitmap(HybridBinarizer(src))).text
    } catch (_: NotFoundException) { null }
}

/** A full-screen camera view that returns the first QR code it reads. */
@Composable
fun QrScanner(onResult: (String) -> Unit, onClose: () -> Unit) {
    val context = LocalContext.current
    var granted by remember { mutableStateOf(ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) }
    var asked by remember { mutableStateOf(granted) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted = it; if (!it) onClose() }
    if (!asked) {
        Rationale(
            stringResource(R.string.qr_title),
            stringResource(R.string.qr_text),
            onContinue = { asked = true; launcher.launch(Manifest.permission.CAMERA) }, onCancel = onClose,
        )
        return
    }
    if (!granted) return
    Dialog(onClose, DialogProperties(usePlatformDefaultWidth = false)) {
        val owner = LocalLifecycleOwner.current
        Box(Modifier.fillMaxSize()) {
            AndroidView(factory = { c ->
                val view = PreviewView(c)
                val future = ProcessCameraProvider.getInstance(c)
                future.addListener({
                    val provider = future.get()
                    val preview = Preview.Builder().build().also { it.surfaceProvider = view.surfaceProvider }
                    var done = false
                    val analysis = ImageAnalysis.Builder().setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST).build()
                    analysis.setAnalyzer(Executors.newSingleThreadExecutor()) { image ->
                        val p = image.planes[0]
                        val row = p.rowStride
                        val bytes = ByteArray(row * image.height).also { p.buffer.get(it) }
                        val text = QrDecoder.decode(bytes, row, image.height)
                        image.close()
                        if (text != null && !done) { done = true; view.post { onResult(text) } }
                    }
                    provider.unbindAll()
                    provider.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
                }, ContextCompat.getMainExecutor(c))
                view
            }, modifier = Modifier.fillMaxSize())
            Button(onClose, Modifier.align(Alignment.BottomCenter).padding(32.dp)) { Text(stringResource(R.string.cancel)) }
        }
    }
}
