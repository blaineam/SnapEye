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
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.graphics.Color
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.Alignment
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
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
import androidx.compose.ui.res.stringResource
import com.blainemiller.snapeye.R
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

@androidx.annotation.StringRes
fun phaseText(p: LinkPhase): Int = when (p) {
    LinkPhase.Idle -> R.string.phase_idle
    LinkPhase.Starting -> R.string.phase_starting
    LinkPhase.Ready -> R.string.phase_ready
    LinkPhase.Connecting -> R.string.phase_connecting
    LinkPhase.Streaming -> R.string.phase_streaming
    LinkPhase.Lost -> R.string.phase_lost
    LinkPhase.Failed -> R.string.phase_failed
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
    // "Try it here": the camera runs for a look at the real controls, and nothing is sent anywhere.
    var tryHere by remember { mutableStateOf(false) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { r ->
        if (r[Manifest.permission.CAMERA] == true && r[Manifest.permission.RECORD_AUDIO] == true) PhoneCameraService.start(context, front)
    }
    fun begin() {
        val missing = needed().filter { ContextCompat.checkSelfPermission(context, it) != PackageManager.PERMISSION_GRANTED }
        if (missing.isEmpty()) PhoneCameraService.start(context, front) else ask = true
    }
    if (ask) Rationale(
        stringResource(R.string.camera_rationale_title),
        stringResource(R.string.camera_rationale),
        onContinue = { ask = false; launcher.launch(needed()) }, onCancel = { ask = false },
    )

    Page(stringResource(R.string.camera_page)) {
        val l = link
        if (l == null) {
            Card {
                Text(stringResource(R.string.camera_intro_title), style = MaterialTheme.typography.titleMedium)
                Text(stringResource(R.string.camera_intro), color = MaterialTheme.colorScheme.onSurfaceVariant)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton({ front = false }, Modifier.testTag("back")) { Text(stringResource(if (!front) R.string.camera_back_on else R.string.camera_back)) }
                    OutlinedButton({ front = true }, Modifier.testTag("front")) { Text(stringResource(if (front) R.string.camera_front_on else R.string.camera_front)) }
                }
                Button({ tryHere = false; begin() }, Modifier.fillMaxWidth().testTag("start-camera")) { Text(stringResource(R.string.camera_start)) }
            }
            Card {
                Text(stringResource(R.string.camera_try_title), style = MaterialTheme.typography.titleMedium)
                Text(stringResource(R.string.camera_try_text), color = MaterialTheme.colorScheme.onSurfaceVariant)
                OutlinedButton({ tryHere = true; begin() }, Modifier.fillMaxWidth().testTag("try-camera")) { Text(stringResource(R.string.camera_try)) }
            }
        } else Live(l, scan, previewOnly = tryHere)
    }
}

@Composable
private fun Live(l: PhoneLink, scan: @Composable (onResult: (String) -> Unit, onClose: () -> Unit) -> Unit, previewOnly: Boolean = false) {
    val context = LocalContext.current
    val phase by l.phase.collectAsState()
    val scope = rememberCoroutineScope()
    var offer by remember { mutableStateOf("") }
    var code by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var scanning by remember { mutableStateOf(false) }
    var showConnect by remember { mutableStateOf(!previewOnly) }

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
        // A 16:9 picture that never grows so tall that a wide tablet crops the person out of it.
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { AndroidView(
            factory = { c -> SurfaceViewRenderer(c).apply { init(l.eglBase.eglBaseContext, null); setEnableHardwareScaler(true) } },
            modifier = Modifier.widthIn(max = 560.dp).fillMaxWidth().aspectRatio(16f / 9f).testTag("camera-preview"),
            onRelease = { it.release() },
        ) { view ->
            // Reading the phase makes this run again once the camera has started and there is a track to show.
            if (phase != LinkPhase.Idle) l.videoTrack?.addSink(view)
        } }
        // Once the picture is really going to the computer, say so where the eye is: on the picture's card.
        if (phase == LinkPhase.Streaming) Text(
            stringResource(R.string.camera_sending), Modifier.testTag("sending").background(Snap.Ok, RoundedCornerShape(8.dp)).padding(horizontal = 12.dp, vertical = 6.dp),
            color = Color.White, style = MaterialTheme.typography.labelLarge,
        )
        if (previewOnly && !showConnect) Text(stringResource(R.string.camera_sample_note), Modifier.testTag("sample-note"), color = MaterialTheme.colorScheme.secondary)
        if (phase != LinkPhase.Streaming) Text(stringResource(phaseText(phase)), Modifier.testTag("phase"), color = if (phase == LinkPhase.Streaming) Snap.Ok else MaterialTheme.colorScheme.onSurfaceVariant)
        OutlinedButton({ l.switchCamera() }, Modifier.testTag("flip")) { Text(stringResource(R.string.camera_switch)) }
    }
    // Connected: the link and code have done their work, so they get out of the way.
    if (phase == LinkPhase.Streaming) Unit
    else if (!showConnect) OutlinedButton({ showConnect = true }, Modifier.fillMaxWidth().testTag("show-connect")) { Text(stringResource(R.string.camera_connect_show)) }
    else Card {
        Text(stringResource(R.string.camera_connect), style = MaterialTheme.typography.titleMedium)
        OutlinedTextField(offer, { offer = it }, Modifier.fillMaxWidth().testTag("offer-field"), label = { Text(stringResource(R.string.camera_link_label)) }, minLines = 2)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button({ make(offer) }, Modifier.testTag("make-code"), enabled = offer.isNotBlank()) { Text(stringResource(R.string.camera_make_code)) }
            OutlinedButton({ scanning = true }) { Text(stringResource(R.string.camera_scan)) }
        }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("error")) }
        code?.let { c ->
            Text(stringResource(R.string.camera_put_code), color = MaterialTheme.colorScheme.onSurfaceVariant)
            OutlinedTextField(c, {}, Modifier.fillMaxWidth().testTag("answer-code"), readOnly = true, minLines = 3, maxLines = 6)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button({
                    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(context.getString(R.string.app_name), c))
                }, Modifier.testTag("copy")) { Text(stringResource(R.string.camera_copy)) }
                OutlinedButton({
                    context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, c), context.getString(R.string.camera_share_code)))
                }) { Text(stringResource(R.string.camera_share)) }
            }
        }
    }
    OutlinedButton({ PhoneCameraService.stop(context) }, Modifier.testTag("stop-camera")) { Text(stringResource(R.string.camera_off)) }
}

fun copyToClipboard(context: Context, text: String) {
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("SnapEye", text))
}
