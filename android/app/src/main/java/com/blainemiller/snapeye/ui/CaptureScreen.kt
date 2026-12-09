package com.blainemiller.snapeye.ui

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.text.format.DateUtils
import android.util.Size
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.TextButton
import androidx.compose.runtime.rememberCoroutineScope
import kotlinx.coroutines.launch
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.capture.CameraBubble
import com.blainemiller.snapeye.capture.CaptureRequests
import com.blainemiller.snapeye.capture.CaptureService
import com.blainemiller.snapeye.capture.CaptureState
import com.blainemiller.snapeye.capture.Library
import com.blainemiller.snapeye.capture.Recording
import com.blainemiller.snapeye.capture.clockText
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** What to do as soon as Android has allowed screen capture. */
private enum class Wanted { None, Record, Shot }

/**
 * One main action: record the screen. A screenshot is the smaller second one. When a recording ends it opens
 * in the player, to cut it down or keep stills from it; older recordings are listed underneath.
 */
@Composable
fun CaptureScreen(onPlaying: (Boolean) -> Unit = {}) {
    val context = LocalContext.current
    val state by CaptureService.state.collectAsState()
    var mic by rememberSaveable { mutableStateOf(false) }
    var system by rememberSaveable { mutableStateOf(false) }
    var bubble by rememberSaveable { mutableStateOf(false) }
    var askBubble by remember { mutableStateOf(false) }
    var explain by remember { mutableStateOf(Wanted.None) }
    var wanted by rememberSaveable { mutableStateOf(Wanted.None) }
    var playing by remember { mutableStateOf<Recording?>(null) }
    var wasRecording by rememberSaveable { mutableStateOf(false) }
    var library by remember { mutableStateOf(0) }
    var deleting by remember { mutableStateOf<Recording?>(null) }
    val scope = rememberCoroutineScope()

    fun record() = CaptureService.record(context, mic, bubble && CameraBubble.canShow(context), system)

    var recordings by remember { mutableStateOf(emptyList<Recording>()) }
    LaunchedEffect(state, library, playing) {
        recordings = withContext(Dispatchers.IO) { runCatching { Library(context.contentResolver).videos() }.getOrDefault(emptyList()) }
    }

    LaunchedEffect(state) {
        val s = state
        if (s is CaptureState.Ready) {
            when (wanted) {
                Wanted.Record -> { wanted = Wanted.None; record() }
                // The first picture is taken a moment later, once Android's own dialog has gone.
                Wanted.Shot -> { wanted = Wanted.None; kotlinx.coroutines.delay(700); CaptureService.screenshot(context) }
                Wanted.None -> {}
            }
            if (wasRecording && s.lastIsVideo && s.lastSaved != null) {
                wasRecording = false
                playing = withContext(Dispatchers.IO) { Library(context.contentResolver).videos().firstOrNull { it.uri == s.lastSaved } }
            }
        }
        if (s is CaptureState.Recording) wasRecording = true
    }

    // From the Quick Settings tile: the same as pressing "Record the screen".
    val asked by CaptureRequests.record.collectAsState()
    LaunchedEffect(asked) {
        if (!asked) return@LaunchedEffect
        CaptureRequests.record.value = false
        playing = null
        when (state) {
            is CaptureState.Ready -> record()
            CaptureState.Idle -> explain = Wanted.Record
            is CaptureState.Recording -> {}
        }
    }

    val consent = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { r ->
        if (r.resultCode == Activity.RESULT_OK) CaptureService.begin(context, r.resultCode, r.data) else wanted = Wanted.None
    }
    val notif = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { consent.launch(CaptureService.consentIntent(context)) }
    val cam = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok -> if (ok) bubble = true }
    val micPerm = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok -> if (ok) mic = true }
    val sysPerm = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok -> if (ok) system = true }

    fun granted(p: String) = ContextCompat.checkSelfPermission(context, p) == PackageManager.PERMISSION_GRANTED

    if (askBubble) Rationale(
        stringResource(R.string.bubble_title), stringResource(R.string.bubble_text),
        onContinue = {
            askBubble = false
            context.startActivity(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:${context.packageName}")))
        },
        onCancel = { askBubble = false },
    )
    if (explain != Wanted.None) Rationale(
        stringResource(R.string.capture_rationale_title), stringResource(R.string.capture_rationale),
        onContinue = {
            wanted = explain
            explain = Wanted.None
            if (Build.VERSION.SDK_INT >= 33 && !granted(Manifest.permission.POST_NOTIFICATIONS)) notif.launch(Manifest.permission.POST_NOTIFICATIONS)
            else consent.launch(CaptureService.consentIntent(context))
        },
        onCancel = { explain = Wanted.None },
    )

    deleting?.let { r ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text(stringResource(R.string.player_delete_title)) },
            text = { Text(stringResource(R.string.player_delete_text)) },
            confirmButton = {
                TextButton({
                    deleting = null
                    scope.launch { withContext(Dispatchers.IO) { runCatching { Library(context.contentResolver).discard(r.uri) } }; library++ }
                }, Modifier.testTag("confirm-delete-row")) { Text(stringResource(R.string.player_delete)) }
            },
            dismissButton = { TextButton({ deleting = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
    val open = playing
    LaunchedEffect(open != null) { onPlaying(open != null) }
    if (open != null) {
        PlayerScreen(open, onBack = { playing = null; library++ })
        return
    }

    Page(stringResource(R.string.tab_capture)) {
        when (val s = state) {
            is CaptureState.Recording -> Card {
                Text(stringResource(R.string.capture_recording), color = Snap.Rec, style = MaterialTheme.typography.titleMedium)
                Text(
                    stringResource(
                        when {
                            s.withMic && s.withSystemAudio -> R.string.capture_with_both
                            s.withMic -> R.string.capture_with_mic
                            s.withSystemAudio -> R.string.capture_with_system
                            else -> R.string.capture_screen_only
                        },
                    ),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                s.notice?.let { Text(it, Modifier.testTag("recording-notice"), color = MaterialTheme.colorScheme.onSurfaceVariant) }
                if (s.withMic) { val level by CaptureService.micLevel.collectAsState(); LevelMeter(level, tag = "recording-level") }
                Button(
                    { CaptureService.stopRecording(context) }, Modifier.fillMaxWidth().heightIn(min = 60.dp).testTag("stop-recording"),
                    colors = ButtonDefaults.buttonColors(containerColor = Snap.Rec, contentColor = Color.White),
                ) { Text(stringResource(R.string.capture_stop)) }
            }
            else -> {
                val ready = s as? CaptureState.Ready
                Card {
                    Text(stringResource(R.string.capture_intro), color = MaterialTheme.colorScheme.onSurfaceVariant)
                    ready?.message?.let { Text(it, Modifier.testTag("capture-message"), color = MaterialTheme.colorScheme.onSurfaceVariant) }
                    Button(
                        { if (ready == null) explain = Wanted.Record else record() },
                        Modifier.fillMaxWidth().heightIn(min = 60.dp).testTag("record"),
                        colors = ButtonDefaults.buttonColors(containerColor = Snap.Rec, contentColor = Color.White),
                    ) { Text(stringResource(R.string.capture_record), style = MaterialTheme.typography.titleMedium) }
                    Option(stringResource(R.string.capture_mic), mic, "mic") { on ->
                        if (!on) mic = false else if (granted(Manifest.permission.RECORD_AUDIO)) mic = true else micPerm.launch(Manifest.permission.RECORD_AUDIO)
                    }
                    if (mic) InputPicker()
                    Option(stringResource(R.string.capture_system), system, "system-audio") { on ->
                        if (!on) system = false else if (granted(Manifest.permission.RECORD_AUDIO)) system = true else sysPerm.launch(Manifest.permission.RECORD_AUDIO)
                    }
                    Option(stringResource(R.string.capture_bubble), bubble, "bubble") { on ->
                        if (!on) bubble = false
                        else if (!CameraBubble.canShow(context)) askBubble = true
                        else if (granted(Manifest.permission.CAMERA)) bubble = true else cam.launch(Manifest.permission.CAMERA)
                    }
                    OutlinedButton(
                        { if (ready == null) explain = Wanted.Shot else CaptureService.screenshot(context) },
                        Modifier.fillMaxWidth().testTag("shot"),
                    ) { Text(stringResource(R.string.capture_shot)) }
                }
                if (ready != null) OutlinedButton({ CaptureService.end(context) }, Modifier.testTag("end-capture")) { Text(stringResource(R.string.capture_end)) }
                Card {
                    Text(stringResource(R.string.recordings_title), style = MaterialTheme.typography.titleMedium)
                    if (recordings.isEmpty()) Text(stringResource(R.string.recordings_none), Modifier.testTag("no-recordings"), color = MaterialTheme.colorScheme.onSurfaceVariant)
                    for ((i, r) in recordings.take(30).withIndex()) RecordingRow(context, r, "recording-$i", onDelete = { deleting = r }) { playing = r }
                }
            }
        }
    }
}

@Composable
private fun Option(label: String, on: Boolean, tag: String, change: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
        Text(label, Modifier.weight(1f))
        Switch(on, change, Modifier.testTag(tag))
    }
}

/** A picture of the recording's start, for when the gallery has not made a thumbnail. */
private fun firstFrame(context: Context, uri: Uri): Bitmap? = runCatching {
    val retriever = MediaMetadataRetriever()
    try {
        retriever.setDataSource(context, uri)
        retriever.getScaledFrameAtTime(0, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, 256, 256)
    } finally { retriever.release() }
}.getOrNull()

@Composable
private fun RecordingRow(context: Context, r: Recording, tag: String, onDelete: () -> Unit, open: () -> Unit) {
    var thumb by remember(r.uri) { mutableStateOf<Bitmap?>(null) }
    LaunchedEffect(r.uri) {
        thumb = withContext(Dispatchers.IO) {
            runCatching { context.contentResolver.loadThumbnail(r.uri, Size(256, 256), null) }.getOrNull() ?: firstFrame(context, r.uri)
        }
    }
    Row(
        Modifier.fillMaxWidth().testTag(tag).clickable(onClick = open),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(Modifier.size(64.dp).clip(RoundedCornerShape(10.dp)), contentAlignment = Alignment.Center) {
            thumb?.let { Image(it.asImageBitmap(), null, Modifier.size(64.dp).testTag("thumbnail"), contentScale = ContentScale.Crop) }
        }
        Column(Modifier.weight(1f)) {
            Text(DateUtils.formatDateTime(context, r.addedSec * 1000, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_MONTH))
            Text(clockText(r.durationMs), color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelMedium)
        }
        TextButton(onDelete, Modifier.testTag("delete-$tag")) { Text(stringResource(R.string.player_delete)) }
    }
}
