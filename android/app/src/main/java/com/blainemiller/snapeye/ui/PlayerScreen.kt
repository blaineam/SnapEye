package com.blainemiller.snapeye.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.widget.VideoView
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RangeSlider
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.capture.Edits
import com.blainemiller.snapeye.capture.Library
import com.blainemiller.snapeye.capture.Marks
import com.blainemiller.snapeye.capture.Recording
import com.blainemiller.snapeye.capture.TrimRange
import com.blainemiller.snapeye.capture.clockText
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Watch a recording; keep a shorter copy of it; mark moments and keep them as full-size pictures. */
@Composable
fun PlayerScreen(recording: Recording, onBack: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val duration = recording.durationMs.coerceAtLeast(1)
    var player by remember { mutableStateOf<VideoView?>(null) }
    var playing by remember { mutableStateOf(false) }
    var position by remember { mutableLongStateOf(0L) }
    var marks by remember(recording.uri) { mutableStateOf(Marks()) }
    var range by remember(recording.uri) { mutableStateOf(TrimRange.of(0, duration, duration)) }
    var message by remember { mutableStateOf<String?>(null) }
    var working by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }

    BackHandler(onBack = onBack)
    LaunchedEffect(playing) {
        while (playing) {
            player?.let { position = it.currentPosition.toLong(); if (!it.isPlaying && position > 0) playing = false }
            delay(200)
        }
    }

    fun seek(ms: Long) { position = ms; player?.seekTo(ms.toInt()) }
    fun job(work: () -> String) {
        working = true
        message = null
        scope.launch {
            message = withContext(Dispatchers.IO) { runCatching(work).getOrElse { context.getString(R.string.player_failed) } }
            working = false
        }
    }

    if (confirmDelete) AlertDialog(
        onDismissRequest = { confirmDelete = false },
        title = { Text(stringResource(R.string.player_delete_title)) },
        text = { Text(stringResource(R.string.player_delete_text)) },
        confirmButton = {
            TextButton({ confirmDelete = false; runCatching { Library(context.contentResolver).discard(recording.uri) }; onBack() }, Modifier.testTag("confirm-delete")) {
                Text(stringResource(R.string.player_delete))
            }
        },
        dismissButton = { TextButton({ confirmDelete = false }) { Text(stringResource(R.string.cancel)) } },
    )

    Page(stringResource(R.string.player_title), maxWidth = 1100.dp) {
        OutlinedButton(onBack, Modifier.testTag("player-back")) { Text(stringResource(R.string.player_back)) }
        val video: @Composable () -> Unit = {
                Card {
                    AndroidView(
                        factory = { c ->
                            VideoView(c).apply {
                                setVideoURI(recording.uri)
                                setOnPreparedListener { seekTo(1) }
                                setOnCompletionListener { playing = false }
                                player = this
                            }
                        },
                        modifier = Modifier.fillMaxWidth().aspectRatio(16f / 9f),
                        onRelease = { it.stopPlayback() },
                    )
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Button({
                            val p = player ?: return@Button
                            if (playing) { p.pause(); playing = false } else { p.start(); playing = true }
                        }, Modifier.testTag("play")) { Text(stringResource(if (playing) R.string.player_pause else R.string.player_play)) }
                        Text("${clockText(position)} / ${clockText(duration)}", Modifier.testTag("position"))
                    }
                    Slider(position.toFloat().coerceIn(0f, duration.toFloat()), { seek(it.toLong()) }, Modifier.testTag("scrub"), valueRange = 0f..duration.toFloat())
                }
        }
        val tools: @Composable () -> Unit = {
                Card {
                    Text(stringResource(R.string.stills_title), style = MaterialTheme.typography.titleMedium)
                    Text(stringResource(R.string.stills_text), color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Button({ marks = marks.add(player?.currentPosition?.toLong()?.takeIf { it > 1 } ?: position) }, Modifier.fillMaxWidth().testTag("mark")) {
                        Text(stringResource(R.string.stills_mark))
                    }
                    for ((i, ms) in marks.at.withIndex()) Row(
                        Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        TextButton({ seek(ms) }, Modifier.testTag("mark-$i")) { Text(clockText(ms)) }
                        TextButton({ marks = marks.remove(ms) }, Modifier.testTag("unmark-$i")) { Text(stringResource(R.string.stills_remove)) }
                    }
                    if (marks.size > 0) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button({
                            job { context.resources.getQuantityString(R.plurals.stills_saved, marks.size, Edits.stills(context, recording.uri, marks.at).size) }
                        }, Modifier.testTag("save-stills"), enabled = !working) { Text(pluralStringResource(R.plurals.stills_save, marks.size, marks.size)) }
                        OutlinedButton({
                            working = true
                            scope.launch {
                                val saved = withContext(Dispatchers.IO) { runCatching { Edits.stills(context, recording.uri, marks.at) }.getOrDefault(emptyList()) }
                                working = false
                                if (saved.isEmpty()) message = context.getString(R.string.player_failed) else share(context, saved)
                            }
                        }, Modifier.testTag("share-stills"), enabled = !working) { Text(stringResource(R.string.stills_share)) }
                    }
                }
                Card {
                    Text(stringResource(R.string.trim_title), style = MaterialTheme.typography.titleMedium)
                    Text(stringResource(R.string.trim_keep, clockText(range.start), clockText(range.end)), Modifier.testTag("trim-text"))
                    RangeSlider(
                        range.start.toFloat()..range.end.toFloat(),
                        { r ->
                            val next = TrimRange.of(r.start.toLong(), r.endInclusive.toLong(), duration)
                            seek(if (next.start != range.start) next.start else next.end)
                            range = next
                        },
                        Modifier.testTag("trim-range"), valueRange = 0f..duration.toFloat(),
                    )
                    Button({
                        job { Edits.trim(context, recording.uri, range.start, range.end); context.getString(R.string.trim_saved) }
                    }, Modifier.fillMaxWidth().testTag("save-trim"), enabled = !working && range.isCut()) { Text(stringResource(R.string.trim_save)) }
                }
                message?.let { Text(it, Modifier.testTag("player-message")) }
                OutlinedButton({ share(context, listOf(recording.uri), "video/mp4") }, Modifier.testTag("share-video")) { Text(stringResource(R.string.player_share)) }
                OutlinedButton({ confirmDelete = true }, Modifier.testTag("delete-recording")) { Text(stringResource(R.string.player_delete)) }
        }
        // On a tablet or a phone held sideways the picture stays in view beside what is done with it.
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            if (maxWidth >= 720.dp) Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(16.dp)) { video() }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(16.dp)) { tools() }
            } else Column(verticalArrangement = Arrangement.spacedBy(16.dp)) { video(); tools() }
        }
    }
}

/** Hands gallery items to another app; the grant lets it read just these. */
internal fun shareIntent(uris: List<Uri>, type: String): Intent {
    val send = if (uris.size == 1) Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uris[0])
    else Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(uris))
    send.type = type
    send.clipData = android.content.ClipData.newRawUri(null, uris[0]).apply { uris.drop(1).forEach { addItem(android.content.ClipData.Item(it)) } }
    send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    return send
}

private fun share(context: Context, uris: List<Uri>, type: String = "image/png") {
    context.startActivity(Intent.createChooser(shareIntent(uris, type), null))
}
