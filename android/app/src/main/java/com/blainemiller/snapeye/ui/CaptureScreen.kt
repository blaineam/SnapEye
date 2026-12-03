package com.blainemiller.snapeye.ui

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import com.blainemiller.snapeye.capture.CaptureService
import com.blainemiller.snapeye.capture.CaptureState

@Composable
fun CaptureScreen() {
    val context = LocalContext.current
    val state by CaptureService.state.collectAsState()
    var mic by remember { mutableStateOf(false) }
    var explain by remember { mutableStateOf(false) }

    val consent = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { r ->
        if (r.resultCode == Activity.RESULT_OK) CaptureService.begin(context, r.resultCode, r.data)
    }
    val notif = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { consent.launch(CaptureService.consentIntent(context)) }
    val micPerm = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok -> if (ok) mic = true }

    if (explain) Rationale(
        "Capture the screen",
        "Android will ask you to allow SnapEye to record or capture your screen, and may let you pick one app or the whole screen. " +
            "Pictures and videos are saved in your gallery (Pictures/SnapEye and Movies/SnapEye) and go nowhere else. " +
            "A notification shows while the screen is being captured, and you can stop from it.",
        onContinue = {
            explain = false
            if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)
                notif.launch(Manifest.permission.POST_NOTIFICATIONS)
            else consent.launch(CaptureService.consentIntent(context))
        },
        onCancel = { explain = false },
    )

    Page("Capture") {
        when (val s = state) {
            CaptureState.Idle -> Card {
                Text("Screenshots and screen video", style = MaterialTheme.typography.titleMedium)
                Text(
                    "Capture this phone's screen, with or without the microphone. Saved in your gallery, nowhere else.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Button({ explain = true }, Modifier.fillMaxWidth().testTag("allow-capture")) { Text("Allow screen capture") }
            }
            is CaptureState.Ready -> {
                Card {
                    Text("Ready", style = MaterialTheme.typography.titleMedium)
                    s.message?.let { Text(it, Modifier.testTag("capture-message"), color = MaterialTheme.colorScheme.onSurfaceVariant) }
                    Button({ CaptureService.screenshot(context) }, Modifier.fillMaxWidth().testTag("shot")) { Text("Take a screenshot") }
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                        Text("Record the microphone")
                        Switch(mic, { on ->
                            if (!on) mic = false
                            else if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) mic = true
                            else micPerm.launch(Manifest.permission.RECORD_AUDIO)
                        }, Modifier.testTag("mic"))
                    }
                    Button({ CaptureService.record(context, mic) }, Modifier.fillMaxWidth().testTag("record")) { Text("Start recording") }
                }
                OutlinedButton({ CaptureService.end(context) }, Modifier.testTag("end-capture")) { Text("Stop sharing the screen") }
            }
            is CaptureState.Recording -> {
                Card {
                    Text("Recording", color = Snap.Rec, style = MaterialTheme.typography.titleMedium)
                    Text(if (s.withMic) "Screen and microphone" else "Screen only", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Button({ CaptureService.stopRecording(context) }, Modifier.fillMaxWidth().testTag("stop-recording"),
                        colors = ButtonDefaults.buttonColors(containerColor = Snap.Rec, contentColor = androidx.compose.ui.graphics.Color.White)) { Text("Stop recording") }
                }
            }
        }
    }
}
