package com.blainemiller.snapeye.ui

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import com.blainemiller.snapeye.camera.LinkPhase
import com.blainemiller.snapeye.camera.PhoneCameraService
import com.blainemiller.snapeye.camera.PhoneLink
import com.blainemiller.snapeye.camera.Mailbox
import com.blainemiller.snapeye.code.SnapCodeException
import com.blainemiller.snapeye.remote.PairingLink
import com.blainemiller.snapeye.remote.RemoteClient
import com.blainemiller.snapeye.remote.RemoteException
import kotlinx.coroutines.launch
import org.webrtc.SurfaceViewRenderer

fun phaseText(p: LinkPhase) = when (p) {
    LinkPhase.Idle -> "Camera off"
    LinkPhase.Starting -> "Starting the camera…"
    LinkPhase.Ready -> "Camera on. Paste the link from SnapEye."
    LinkPhase.Connecting -> "Connecting…"
    LinkPhase.Streaming -> "Streaming to your computer"
    LinkPhase.Lost -> "Connection lost. Waiting for it to come back…"
    LinkPhase.Failed -> "Couldn't connect. Make a new link in SnapEye and paste it here. Both devices need to be on the same network."
}

private fun needed(): Array<String> =
    buildList {
        add(Manifest.permission.CAMERA); add(Manifest.permission.RECORD_AUDIO)
        if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
    }.toTypedArray()

/** Use this phone as the camera and microphone of SnapEye on a computer or in a browser. */
@Composable
fun CameraScreen(scan: @Composable (onResult: (String) -> Unit, onClose: () -> Unit) -> Unit = { _, _ -> }) {
    val context = LocalContext.current
    val link by PhoneCameraService.link.collectAsState()
    var ask by remember { mutableStateOf(false) }
    var front by remember { mutableStateOf(false) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { r ->
        if (r[Manifest.permission.CAMERA] == true && r[Manifest.permission.RECORD_AUDIO] == true) PhoneCameraService.start(context, front)
    }
    fun begin() {
        val missing = needed().filter { ContextCompat.checkSelfPermission(context, it) != PackageManager.PERMISSION_GRANTED }
        if (missing.isEmpty()) PhoneCameraService.start(context, front) else ask = true
    }
    if (ask) Rationale(
        "Camera and microphone",
        "SnapEye sends this phone's picture and sound straight to your computer over your own network. " +
            "Nothing is uploaded and nothing is recorded on the phone. Android will ask for the camera and the microphone, " +
            "and for notifications so it can show that the camera is on while the screen sleeps.",
        onContinue = { ask = false; launcher.launch(needed()) }, onCancel = { ask = false },
    )

    Page("Phone camera") {
        val l = link
        if (l == null) {
            Card {
                Text("Use this phone as a camera", style = MaterialTheme.typography.titleMedium)
                Text(
                    "Start the camera, then paste the link SnapEye shows on your computer (or in its browser version). " +
                        "You get a short code to put back. After that the picture flows directly, with no account and no server.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton({ front = false }, Modifier.testTag("back")) { Text(if (!front) "● Back camera" else "Back camera") }
                    OutlinedButton({ front = true }, Modifier.testTag("front")) { Text(if (front) "● Front camera" else "Front camera") }
                }
                Button(::begin, Modifier.fillMaxWidth().testTag("start-camera")) { Text("Start the camera") }
            }
        } else Live(l, scan)
    }
}

@Composable
private fun Live(l: PhoneLink, scan: @Composable (onResult: (String) -> Unit, onClose: () -> Unit) -> Unit) {
    val context = LocalContext.current
    val phase by l.phase.collectAsState()
    val scope = rememberCoroutineScope()
    var offer by remember { mutableStateOf("") }
    var code by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var scanning by remember { mutableStateOf(false) }

    fun make(text: String) = scope.launch {
        error = null
        try {
            val host = PairingLink.parse(text)
            if (host?.session != null) {
                // A link with a waiting connection: the answer goes back by itself, nothing to copy.
                Mailbox.connect(host, RemoteClient(host.base, host.token)) { l.answer(it) }
                code = null
            } else code = l.answer(text)
        } catch (e: SnapCodeException) { error = e.message } catch (e: RemoteException) { error = e.message }
    }
    if (scanning) scan({ t -> scanning = false; offer = t; make(t) }, { scanning = false })

    Card {
        AndroidView(
            factory = { c -> SurfaceViewRenderer(c).apply { init(l.eglBase.eglBaseContext, null); setEnableHardwareScaler(true) } },
            modifier = Modifier.fillMaxWidth().height(220.dp),
            onRelease = { it.release() },
        ) { view -> l.videoTrack?.addSink(view) }
        Text(phaseText(phase), Modifier.testTag("phase"), color = if (phase == LinkPhase.Streaming) Snap.Ok else MaterialTheme.colorScheme.onSurfaceVariant)
        OutlinedButton({ l.switchCamera() }, Modifier.testTag("flip")) { Text("Switch camera") }
    }
    Card {
        Text("Connect", style = MaterialTheme.typography.titleMedium)
        OutlinedTextField(offer, { offer = it }, Modifier.fillMaxWidth().testTag("offer-field"), label = { Text("Link from SnapEye") }, minLines = 2)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button({ make(offer) }, Modifier.testTag("make-code"), enabled = offer.isNotBlank()) { Text("Make my code") }
            OutlinedButton({ scanning = true }) { Text("Scan") }
        }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("error")) }
        code?.let { c ->
            Text("Put this code into SnapEye on your computer:", color = MaterialTheme.colorScheme.onSurfaceVariant)
            OutlinedTextField(c, {}, Modifier.fillMaxWidth().testTag("answer-code"), readOnly = true, minLines = 3, maxLines = 6)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button({
                    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("SnapEye code", c))
                }, Modifier.testTag("copy")) { Text("Copy") }
                OutlinedButton({
                    context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, c), "Share the code"))
                }) { Text("Share") }
            }
        }
    }
    OutlinedButton({ PhoneCameraService.stop(context) }, Modifier.testTag("stop-camera")) { Text("Turn the camera off") }
}

fun copyToClipboard(context: Context, text: String) {
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("SnapEye", text))
}
