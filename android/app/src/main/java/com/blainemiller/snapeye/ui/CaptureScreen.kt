package com.blainemiller.snapeye.ui

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.capture.CameraBubble
import com.blainemiller.snapeye.capture.CaptureRequests
import com.blainemiller.snapeye.capture.CaptureService
import com.blainemiller.snapeye.capture.CaptureState
import com.blainemiller.snapeye.capture.Library
import com.blainemiller.snapeye.capture.Recording
import com.blainemiller.snapeye.capture.Thumbs
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** What to do as soon as Android has allowed screen capture. */
private enum class Wanted { None, Record, Shot }

/**
 * One main action: record the screen. A screenshot is the smaller second one. When a recording ends it opens
 * in the viewer, to cut it down or keep stills from it; older recordings are listed underneath.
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
    // The open recording is kept through a turn of the device, so turning it does not close the viewer.
    var playing by rememberSaveable(stateSaver = RecordingSaver) { mutableStateOf<Recording?>(null) }
    var wasRecording by rememberSaveable { mutableStateOf(false) }
    var library by remember { mutableStateOf(0) }
    var listMessage by remember { mutableStateOf<String?>(null) }
    val deleter = rememberDeleter { _, ok ->
        listMessage = if (ok) null else context.getString(R.string.viewer_delete_failed)
        library++
    }

    fun record() = CaptureService.record(context, mic, bubble && CameraBubble.canShow(context), system)

    var recordings by remember { mutableStateOf(emptyList<Recording>()) }
    LaunchedEffect(state, library, playing) {
        recordings = withContext(Dispatchers.IO) {
            runCatching { Library(context.contentResolver).videos() }.getOrDefault(emptyList())
                // Thumbnails of recordings that are gone go with them.
                .also { found -> runCatching { Thumbs.sweep(context.cacheDir, found.map { it.key }.toSet()) } }
        }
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

    DeleteDialog(deleter, marks = false, tag = "confirm-delete-row", inViewer = false)
    val open = playing
    LaunchedEffect(open != null) { onPlaying(open != null) }
    // The viewer has a window of its own over the app, so the tab bar is covered and the picture has every edge.
    if (open != null) ViewerDialog(onClose = { playing = null; library++ }) {
        key(open.uri) {
            PlayerScreen(open, onDeleted = { playing = null; listMessage = null; library++ }, onBack = { playing = null; library++ })
        }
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
                    listMessage?.let { Text(it, Modifier.testTag("recordings-message"), color = MaterialTheme.colorScheme.onSurfaceVariant) }
                    for ((i, r) in recordings.take(30).withIndex()) RecordingRow(context, r, "recording-$i", onDelete = { deleter.ask(r) }) { playing = r }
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

@Composable
private fun RecordingRow(context: Context, r: Recording, tag: String, onDelete: () -> Unit, open: () -> Unit) {
    var thumb by remember(r.uri) { mutableStateOf<Bitmap?>(null) }
    // The first moment that is not dark, not the first frame: a screen recording begins on SnapEye's own dark screen.
    LaunchedEffect(r.uri, r.key) { thumb = Thumbs.poster(context, r)?.picture }
    Row(
        Modifier.fillMaxWidth().testTag(tag).clickable(onClick = open),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // Until its picture is ready the row keeps the picture's place, so nothing jumps when it arrives.
        Box(
            Modifier.size(64.dp).clip(RoundedCornerShape(10.dp)).background(MaterialTheme.colorScheme.surfaceVariant)
                .border(1.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(10.dp)),
            contentAlignment = Alignment.Center,
        ) {
            thumb?.let { Image(it.asImageBitmap(), null, Modifier.size(64.dp).testTag("thumbnail"), contentScale = ContentScale.Crop) }
        }
        Column(Modifier.weight(1f)) {
            // The same words the viewer's title uses; the length tells copies made in one sitting apart.
            Text(shortTitle(context, r))
            Text(dateAndLength(context, r), color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelMedium)
        }
        // A quiet icon rather than a word: on a narrow screen the word took the room the title needs.
        val deleteWord = stringResource(R.string.player_delete)
        Box(
            Modifier.size(48.dp).clip(RoundedCornerShape(24.dp)).clickable(role = Role.Button, onClick = onDelete)
                .testTag("delete-$tag").semantics { contentDescription = deleteWord },
            contentAlignment = Alignment.Center,
        ) { Icon(Icons.Outlined.Delete, null, tint = MaterialTheme.colorScheme.error) }
    }
}
