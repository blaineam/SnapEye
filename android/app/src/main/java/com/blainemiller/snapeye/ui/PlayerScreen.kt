package com.blainemiller.snapeye.ui

import android.content.Context
import android.content.Intent
import android.media.MediaPlayer
import android.net.Uri
import android.view.accessibility.AccessibilityManager
import android.widget.VideoView
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Collections
import androidx.compose.material.icons.outlined.ContentCut
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Pause
import androidx.compose.material.icons.outlined.PhotoCamera
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.outlined.PushPin
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.SkipNext
import androidx.compose.material.icons.outlined.SkipPrevious
import androidx.compose.material.icons.outlined.VideocamOff
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.boundsInParent
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.capture.Clip
import com.blainemiller.snapeye.capture.Edits
import com.blainemiller.snapeye.capture.Marks
import com.blainemiller.snapeye.capture.Recording
import com.blainemiller.snapeye.capture.Thumbs
import com.blainemiller.snapeye.capture.TrimRange
import com.blainemiller.snapeye.capture.Viewer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What the viewer is busy with; while it is, the other saving and deleting buttons wait. */
private enum class Work { Share, Frame, Frames, Trim }

/**
 * The platform's video view, driven exactly: every seek lands on the very frame asked for (the view's own
 * seek only reaches key frames), and a new seek is sent only when the last has landed, always ending on the
 * newest place asked for, so the picture follows a finger without falling behind.
 */
private class Playback {
    var view: VideoView? = null
    private var player: MediaPlayer? = null
    var seeking = false
        private set
    private var wanted = -1L

    /** Called each time the view has (re)prepared the file: at first, and again whenever its surface comes back. */
    fun prepared(mp: MediaPlayer, at: Long) {
        player = mp
        seeking = false
        mp.setOnSeekCompleteListener { landed() }
        seek(if (wanted >= 0) wanted else at)
    }

    fun seek(ms: Long) {
        val p = player
        if (p == null || seeking) { wanted = ms; return }
        wanted = -1
        seeking = true
        try {
            p.seekTo(ms, MediaPlayer.SEEK_CLOSEST)
        } catch (e: IllegalStateException) {
            // The view let go of this player (its surface went away); the next prepare seeks here.
            seeking = false
            player = null
            wanted = ms
        }
    }

    private fun landed() {
        seeking = false
        val next = wanted
        if (next >= 0) seek(next)
    }

    fun start() { runCatching { view?.start() } }
    fun pause() { runCatching { view?.pause() } }
    fun position(): Long? = runCatching { view?.currentPosition?.toLong() }.getOrNull()

    fun release() {
        player = null
        runCatching { view?.stopPlayback() }
        view = null
    }
}

/**
 * The recording viewer (design/RECORDING-VIEWER.md): the recording fills the window at its own shape, and
 * everything else floats over it. A filmstrip scrubs, shows the marks and, in Trim mode, carries the two
 * handles; one toolbar holds share, mark, save frame, trim and delete. Nothing scrolls. It fills whatever
 * hosts it: the app shows it in a window of its own ([ViewerDialog]) so the tab bar is covered.
 *
 * [onBack] closes it; [onDeleted] is called instead once the recording has really been deleted.
 */
@Composable
fun PlayerScreen(recording: Recording, onDeleted: (() -> Unit)? = null, onBack: () -> Unit) {
    SnapEyeTheme(dark = true) { Viewing(recording, onDeleted ?: onBack, onBack) }
}

@Composable
private fun Viewing(recording: Recording, onDeleted: () -> Unit, onBack: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val playback = remember { Playback() }

    var opened by remember { mutableStateOf<Clip.Opened?>(null) }
    var position by rememberSaveable { mutableLongStateOf(-1L) }
    var markTimes by rememberSaveable { mutableStateOf(longArrayOf()) }
    var trimming by rememberSaveable { mutableStateOf(false) }
    var trimStart by rememberSaveable { mutableLongStateOf(0L) }
    var trimEnd by rememberSaveable { mutableLongStateOf(0L) }
    var startActive by rememberSaveable { mutableStateOf(true) }
    var before by rememberSaveable { mutableLongStateOf(0L) }
    var chrome by rememberSaveable { mutableStateOf(true) }
    // Until the playhead is moved by hand, Play starts at the very beginning, wherever the viewer opened.
    var untouched by rememberSaveable { mutableStateOf(true) }
    var playing by remember { mutableStateOf(false) }
    var note by remember { mutableStateOf<String?>(null) }
    var noteCount by remember { mutableIntStateOf(0) }
    var working by remember { mutableStateOf<Work?>(null) }
    var shareMenu by remember { mutableStateOf(false) }
    var tiles by remember { mutableStateOf(emptyList<ImageBitmap?>()) }
    var pictureAt by remember { mutableStateOf<Rect?>(null) }

    val clip = (opened as? Clip.Opened.Ok)?.clip
    val duration = clip?.durationMs ?: recording.durationMs.coerceAtLeast(1)
    val frame = Viewer.frameMs(clip?.frameRate ?: 0f)
    val marks = Marks(markTimes.toList())
    val range = TrimRange(trimStart, trimEnd, duration)
    val at = position.coerceIn(0, duration)
    // Read afresh where a step runs after a wait: what was true when it was asked may not be true now.
    fun here(): Long = position.coerceIn(0, duration)
    fun kept(): TrimRange = TrimRange(trimStart, trimEnd, duration)

    fun say(text: String) { note = text; noteCount++ }

    val deleter = rememberDeleter { _, ok -> if (ok) onDeleted() else say(context.getString(R.string.viewer_delete_failed)) }
    val busy = working != null || deleter.busy

    // What can be known before a picture is drawn: whether it can be played at all, its shape, and the
    // moment to open on (the first that is not dark; see Viewer.posterTime).
    LaunchedEffect(recording.uri) {
        val o = withContext(Dispatchers.IO) { Clip.open(context, recording.uri) }
        if (o is Clip.Opened.Ok && position < 0) {
            val poster = withContext(Dispatchers.IO) { Thumbs.knownPosterTime(context, recording) } ?: Thumbs.poster(context, recording)?.atMs
            position = (poster ?: 0L).coerceIn(0, o.clip.durationMs)
        }
        if (position < 0) position = 0
        opened = o
    }

    fun pause() {
        if (!playing) return
        playback.pause()
        playing = false
        playback.position()?.let { position = it.coerceIn(0, duration) }
    }
    fun seek(ms: Long) {
        val to = ms.coerceIn(0, duration)
        position = to
        playback.seek(to)
    }
    fun play() {
        if (clip == null) return
        if (trimming) {
            if (here() >= trimEnd - 50 || here() < trimStart) seek(trimStart)
        } else if (untouched || here() >= duration - 50) {
            seek(0)
        }
        untouched = false
        playback.start()
        playing = true
    }
    // Once, when it opens: a still first picture read as "nothing loaded". Not again after a turn of the phone.
    var started by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(clip != null) {
        if (clip != null && !started) {
            started = true
            if (ViewerLook.playsOnOpen) play()
        }
    }
    fun scrub(ms: Long) {
        pause()
        untouched = false
        seek(if (trimming) ms.coerceIn(trimStart, trimEnd) else ms)
    }
    fun moveHandle(side: Viewer.Handle, ms: Long) {
        pause()
        val next = if (side == Viewer.Handle.Start) kept().movingStart(ms) else kept().movingEnd(ms)
        trimStart = next.start
        trimEnd = next.end
        startActive = side == Viewer.Handle.Start
        seek(if (side == Viewer.Handle.Start) next.start else next.end)
    }
    // A copy made without re-encoding can only begin on a key frame, so the start handle comes to rest on
    // one: the picture and the time shown are then the copy's real first frame.
    fun settleHandle(side: Viewer.Handle) {
        startActive = side == Viewer.Handle.Start
        val asked = trimStart
        if (side != Viewer.Handle.Start || asked <= 0) return
        scope.launch {
            val key = withContext(Dispatchers.IO) { Edits.keyFrame(context, recording.uri, asked) } ?: return@launch
            if (trimming && trimStart == asked && key != asked) moveHandle(Viewer.Handle.Start, key)
        }
    }
    fun stepFrame(frames: Int) {
        if (!trimming) {
            pause()
            untouched = false
            seek(Viewer.step(here(), frames, frame, duration))
        } else if (!startActive) {
            moveHandle(Viewer.Handle.End, Viewer.step(trimEnd, frames, frame, duration))
        } else {
            // The start can only rest on key frames, so a nudge goes to the next one that way.
            val from = trimStart
            scope.launch {
                val key = withContext(Dispatchers.IO) {
                    if (frames > 0) Edits.keyFrame(context, recording.uri, from, Edits.Key.After)
                    else if (from > 0) Edits.keyFrame(context, recording.uri, from - 1) else null
                } ?: return@launch
                if (trimming && trimStart == from) moveHandle(Viewer.Handle.Start, key)
            }
        }
    }
    fun enterTrim() {
        if (!Viewer.canTrim(duration)) { say(context.getString(R.string.viewer_too_short)); return }
        pause()
        before = here()
        trimStart = 0
        trimEnd = duration
        startActive = true
        trimming = true
    }
    fun cancelTrim() {
        pause()
        trimming = false
        seek(before)
    }
    fun saveTrim() {
        if (busy || !kept().isCut()) return
        pause()
        val from = trimStart
        val to = trimEnd
        working = Work.Trim
        scope.launch {
            val saved = withContext(Dispatchers.IO) { runCatching { Edits.trim(context, recording.uri, from, to) }.isSuccess }
            working = null
            if (saved) {
                trimming = false
                seek(before)
                say(context.getString(R.string.trim_saved, Viewer.clock(to - from)))
            } else {
                say(context.getString(R.string.viewer_trim_failed))
            }
        }
    }
    fun saveFrames(kind: Work, moments: List<Long>) {
        if (busy || moments.isEmpty()) return
        working = kind
        scope.launch {
            val saved = withContext(Dispatchers.IO) { runCatching { Edits.stills(context, recording.uri, moments).size }.getOrDefault(0) }
            working = null
            say(if (saved == 0) context.getString(R.string.viewer_frame_failed) else context.resources.getQuantityString(R.plurals.stills_saved, saved, saved))
        }
    }
    fun shareFrames() {
        if (busy || marks.size == 0) return
        val moments = marks.at
        working = Work.Share
        scope.launch {
            val saved = withContext(Dispatchers.IO) { runCatching { Edits.stills(context, recording.uri, moments) }.getOrDefault(emptyList()) }
            working = null
            if (saved.isEmpty()) say(context.getString(R.string.viewer_frame_failed)) else share(context, saved)
        }
    }
    // Mark never pauses. While playing it always adds; paused on a mark, it takes that mark away.
    val onMark = if (playing) -1 else Viewer.markIndex(at, marks.at, 199)
    fun mark() {
        if (onMark >= 0) {
            markTimes = marks.remove(marks.at[onMark]).at.toLongArray()
            say(context.getString(R.string.viewer_mark_removed))
        } else {
            val now = if (playing) (playback.position() ?: at).coerceIn(0, duration) else at
            markTimes = marks.add(now).at.toLongArray()
            say(context.getString(R.string.viewer_marked, Viewer.clock(now)))
        }
    }

    // System back leaves Trim first, then the viewer. Nothing is left half done by it.
    BackHandler { if (working == Work.Trim) Unit else if (trimming) cancelTrim() else onBack() }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { pause() }

    LaunchedEffect(playing) {
        while (playing) {
            val now = playback.position()
            if (now != null && !playback.seeking) {
                if (trimming && now >= trimEnd) {
                    playback.pause()
                    playing = false
                    seek(trimEnd)
                } else {
                    position = now.coerceIn(0, duration)
                }
            }
            delay(50)
        }
    }
    LaunchedEffect(noteCount) {
        if (note != null) { delay(ViewerLook.noteMs); note = null }
    }

    // The controls cannot be put away while they are needed, or by someone who could not find them again.
    val shown = chrome || trimming || busy || clip == null
    val view = LocalView.current
    val window = (view.parent as? DialogWindowProvider)?.window
    DisposableEffect(window, shown) {
        // Where the window is the whole screen its bars go away with the controls. Where it is the app's area
        // between the bars they stay: hiding them would make that area larger and the picture would move.
        if (window != null && viewerOwnsTheEdges) {
            val bars = WindowCompat.getInsetsController(window, view)
            bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            if (shown) bars.show(WindowInsetsCompat.Type.systemBars()) else bars.hide(WindowInsetsCompat.Type.systemBars())
        }
        onDispose { }
    }

    BoxWithConstraints(Modifier.fillMaxSize().background(Color.Black).testTag("player-root")) {
        val layout = Viewer.layout(maxWidth.value, maxHeight.value)

        // The picture: the whole recording at its own shape, as large as the window allows, never cropped.
        if (clip != null) Box(
            Modifier.align(Alignment.Center).aspectRatio(clip.aspect).onGloballyPositioned { pictureAt = it.boundsInParent() }.testTag("player-video"),
        ) {
            AndroidView(
                factory = { c ->
                    VideoView(c).apply {
                        setOnPreparedListener { mp -> playback.prepared(mp, position.coerceAtLeast(0)) }
                        setOnCompletionListener { playing = false; position = duration }
                        setOnErrorListener { _, _, _ -> playing = false; opened = Clip.Opened.Broken; true }
                        setVideoURI(recording.uri)
                        playback.view = this
                    }
                },
                // Clipped, so what the video view wipes to let its picture through is its own frame and no more.
                modifier = Modifier.fillMaxSize().clipToBounds(),
                onRelease = { playback.release() },
            )
        }

        // One tap on the picture puts the controls away or brings them back. The picture does not move.
        val toggleLabel = stringResource(if (shown) R.string.viewer_hide_controls else R.string.viewer_show_controls)
        val pictureLabel = stringResource(R.string.player_title)
        // The black around the picture is painted here, after the video view and never under it. On older
        // systems the video view, to let its picture through, wipes everything painted before it in the whole
        // window and not only in its own frame: a background under it would be gone, and whatever is behind
        // the viewer's window would show through.
        val around = if (clip != null) pictureAt else null
        Box(
            Modifier.fillMaxSize()
                .drawBehind {
                    if (around == null) {
                        drawRect(Color.Black)
                    } else {
                        val top = around.top.coerceIn(0f, size.height)
                        val bottom = around.bottom.coerceIn(top, size.height)
                        val left = around.left.coerceIn(0f, size.width)
                        val right = around.right.coerceIn(left, size.width)
                        drawRect(Color.Black, Offset.Zero, Size(size.width, top))
                        drawRect(Color.Black, Offset(0f, bottom), Size(size.width, size.height - bottom))
                        drawRect(Color.Black, Offset(0f, top), Size(left, bottom - top))
                        drawRect(Color.Black, Offset(right, top), Size(size.width - right, bottom - top))
                    }
                }
                .testTag("player-surface").semantics { contentDescription = pictureLabel }
                .clickable(remember { MutableInteractionSource() }, indication = null, onClickLabel = toggleLabel) {
                    val reader = (context.getSystemService(Context.ACCESSIBILITY_SERVICE) as? AccessibilityManager)?.isTouchExplorationEnabled == true
                    if (clip != null && !trimming && !busy) chrome = if (reader) true else !chrome
                },
        )

        when (opened) {
            Clip.Opened.Broken -> Unplayable(R.string.viewer_unplayable, R.string.viewer_unplayable_help, Modifier.align(Alignment.Center))
            Clip.Opened.Empty -> Unplayable(R.string.viewer_empty, R.string.viewer_empty_help, Modifier.align(Alignment.Center))
            Clip.Opened.Gone -> Unplayable(R.string.viewer_gone, null, Modifier.align(Alignment.Center))
            else -> {}
        }

        if (shown) Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).padding(8.dp)) {
            // ---- top bar
            Box(
                Modifier.align(Alignment.TopCenter).widthIn(max = Viewer.PANEL_MAX.dp).fillMaxWidth().heightIn(min = layout.barHeight.dp)
                    .viewerGlass().testTag("player-top-bar"),
            ) {
                if (!trimming) TextButton(
                    onBack, Modifier.align(Alignment.CenterStart).padding(start = 4.dp).testTag("player-back"),
                    colors = ButtonDefaults.textButtonColors(contentColor = ViewerLook.Text),
                ) { Text(stringResource(R.string.viewer_done)) }
                val name = if (trimming) stringResource(R.string.trim_title) else shortTitle(context, recording)
                val sub = dateAndLength(context, recording, duration)
                // Centred in the window where both lines fit beside Done; on a narrow phone it takes the room
                // Done leaves, so the date and length are not cut short. Trim has no Done to make room for.
                val narrow = this@BoxWithConstraints.maxWidth < 400.dp
                val side = if (trimming) 12.dp else if (narrow) 76.dp else 88.dp
                Column(
                    Modifier.align(Alignment.Center)
                        .padding(start = side, end = if (narrow) 12.dp else side, top = 4.dp, bottom = 4.dp)
                        .testTag("player-title").semantics(mergeDescendants = true) { },
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    if (layout.compact) {
                        // A short window has room for one line.
                        Text(
                            stringResource(R.string.viewer_date_length, name, sub), color = ViewerLook.Text, style = ViewerType.title,
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    } else {
                        Text(name, color = ViewerLook.Text, style = ViewerType.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(sub, color = ViewerLook.Muted, style = ViewerType.sub, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }

            Column(
                Modifier.align(Alignment.BottomCenter).widthIn(max = Viewer.PANEL_MAX.dp).fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                // ---- the marked-frames chip: the one place marks become pictures together
                if (clip != null && marks.size > 0 && !trimming) {
                    val chipShape = RoundedCornerShape(18.dp)
                    val saveAll = stringResource(R.string.viewer_save_marked)
                    Row(
                        Modifier.align(Alignment.End).height(36.dp).clip(chipShape).background(ViewerLook.Glass).border(1.dp, ViewerLook.GlassEdge, chipShape)
                            .clickable(enabled = !busy) { saveFrames(Work.Frames, marks.at) }
                            .alpha(if (busy && working != Work.Frames) 0.45f else 1f)
                            .padding(horizontal = 12.dp).testTag("save-stills").semantics { contentDescription = saveAll },
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        if (working == Work.Frames) CircularProgressIndicator(Modifier.size(16.dp), color = ViewerLook.Text, strokeWidth = 2.dp)
                        else Icon(Icons.Outlined.Collections, null, Modifier.size(18.dp), tint = ViewerLook.Text)
                        Text(saveAll, color = ViewerLook.Text, style = ViewerType.sub, maxLines = 1)
                        Text(
                            marks.size.toString(),
                            Modifier.clip(RoundedCornerShape(9.dp)).background(ViewerLook.AccentSoft).padding(horizontal = 7.dp, vertical = 1.dp),
                            color = ViewerLook.Accent, style = ViewerType.sub,
                        )
                    }
                }

                // ---- bottom panel
                if (opened != null && opened != Clip.Opened.Gone) Column(
                    Modifier.fillMaxWidth().viewerGlass().padding(8.dp).testTag("player-bottom-panel"),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (clip != null) {
                        // Strip width, near enough to choose how many tiles: the panel less its buttons.
                        val stripWidth = layout.panelWidth - 16f - 2 * Viewer.INSET - if (layout.compact) 3 * 44f + 112f else 48f
                        val count = Viewer.tileCount(stripWidth, layout.stripHeight, clip.aspect)
                        LaunchedEffect(clip, count) {
                            // While the window is still changing size the old tiles stay, stretched.
                            if (tiles.isNotEmpty()) delay(300)
                            var fresh = List<ImageBitmap?>(count) { null }
                            Thumbs.tiles(context, recording, clip.durationMs, count) { i, tile ->
                                val image = tile.asImageBitmap()
                                withContext(Dispatchers.Main) {
                                    fresh = fresh.toMutableList().also { it[i] = image }
                                    tiles = fresh
                                }
                            }
                        }

                        val back: @Composable () -> Unit = {
                            IconTool(Icons.Outlined.SkipPrevious, stringResource(R.string.viewer_frame_back), "frame-back", enabled = !busy, repeat = true) { stepFrame(-1) }
                        }
                        val forward: @Composable () -> Unit = {
                            IconTool(Icons.Outlined.SkipNext, stringResource(R.string.viewer_frame_forward), "frame-forward", enabled = !busy, repeat = true) { stepFrame(1) }
                        }
                        val playButton: @Composable () -> Unit = {
                            IconTool(
                                if (playing) Icons.Outlined.Pause else Icons.Outlined.PlayArrow,
                                stringResource(if (playing) R.string.player_pause else R.string.player_play), "play", enabled = working != Work.Trim,
                            ) { if (playing) pause() else play() }
                        }
                        val reading: @Composable () -> Unit = {
                            if (trimming) Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                Text(
                                    stringResource(R.string.viewer_trim_length, Viewer.clock(range.length), Viewer.clock(duration)),
                                    Modifier.testTag("trim-length").semantics { liveRegion = LiveRegionMode.Polite },
                                    color = ViewerLook.Text, style = ViewerType.time, maxLines = 2, textAlign = TextAlign.Center,
                                )
                                // The one place the screen says the original is safe. (In a short window the same words sit in the row below.)
                                if (!layout.compact) Text(
                                    stringResource(R.string.viewer_original_kept), Modifier.testTag("trim-original"),
                                    color = ViewerLook.Muted, style = ViewerType.sub.copy(fontSize = 12.sp), maxLines = 2, textAlign = TextAlign.Center,
                                )
                            } else Text(
                                stringResource(R.string.viewer_time, Viewer.clock(at), Viewer.clock(duration)),
                                Modifier.testTag("position"), color = ViewerLook.Text, style = ViewerType.time, maxLines = 1,
                            )
                        }
                        val markLabels = marks.at.mapIndexed { i, ms -> stringResource(R.string.viewer_mark_at, (i + 1).toString(), Viewer.clock(ms)) }
                        val positionLabel = stringResource(R.string.viewer_position)
                        val positionValue = stringResource(R.string.viewer_position_value, Viewer.clock(at), Viewer.clock(duration))
                        val startLabel = stringResource(R.string.viewer_trim_start)
                        val endLabel = stringResource(R.string.viewer_trim_end)
                        val strip: @Composable (Modifier) -> Unit = { m ->
                            Filmstrip(
                                m.height(layout.stripHeight.dp), duration, at, marks.at, tiles,
                                trim = if (trimming) range else null, active = if (startActive) Viewer.Handle.Start else Viewer.Handle.End,
                                enabled = working != Work.Trim,
                                positionLabel = positionLabel, positionValue = positionValue, markLabels = markLabels,
                                trimStartLabel = startLabel, trimEndLabel = endLabel,
                                onScrub = { scrub(it) }, onMark = { pause(); untouched = false; seek(it) },
                                onHandle = { side, ms -> moveHandle(side, ms) }, onHandleDone = { settleHandle(it) },
                            )
                        }
                        // Time runs left to right whatever the language's direction, as on every timeline.
                        CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
                            if (layout.compact) {
                                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                    playButton(); back(); strip(Modifier.weight(1f)); forward()
                                    Box(Modifier.widthIn(min = 96.dp, max = 132.dp).padding(start = 4.dp), contentAlignment = Alignment.Center) { reading() }
                                }
                            } else {
                                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                    back(); Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { reading() }; forward()
                                }
                                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                    playButton(); Spacer(Modifier.width(4.dp)); strip(Modifier.weight(1f))
                                }
                            }
                        }
                    }

                    if (trimming) Row(
                        Modifier.fillMaxWidth().heightIn(min = layout.toolbarHeight.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        TextButton(
                            { cancelTrim() }, Modifier.testTag("trim-cancel"), enabled = working != Work.Trim,
                            colors = ButtonDefaults.textButtonColors(contentColor = ViewerLook.Text),
                        ) { Text(stringResource(R.string.cancel)) }
                        if (layout.compact) Text(
                            stringResource(R.string.viewer_original_kept), Modifier.weight(1f).padding(horizontal = 8.dp).testTag("trim-original"),
                            color = ViewerLook.Muted, style = ViewerType.sub, maxLines = 2, textAlign = TextAlign.Center,
                        )
                        // The one filled button the viewer ever shows.
                        Button(
                            { saveTrim() }, Modifier.testTag("save-trim"), enabled = !busy && range.isCut(),
                            colors = ButtonDefaults.buttonColors(
                                containerColor = ViewerLook.Accent, contentColor = ViewerLook.OnAccent,
                                disabledContainerColor = ViewerLook.Surface2, disabledContentColor = ViewerLook.Muted,
                            ),
                        ) {
                            if (working == Work.Trim) {
                                CircularProgressIndicator(Modifier.size(16.dp), color = ViewerLook.Muted, strokeWidth = 2.dp)
                                Spacer(Modifier.width(8.dp))
                            }
                            Text(stringResource(if (working == Work.Trim) R.string.viewer_saving else R.string.trim_save))
                        }
                    } else BoxWithConstraints(Modifier.fillMaxWidth().testTag("player-toolbar")) {
                        val shareWord = stringResource(R.string.viewer_share)
                        val markWord = stringResource(R.string.viewer_mark)
                        val frameWord = stringResource(R.string.viewer_frame)
                        val trimWord = stringResource(R.string.trim_title)
                        val deleteWord = stringResource(R.string.player_delete)
                        val words = if (clip != null) listOf(shareWord, markWord, frameWord, trimWord, deleteWord) else listOf(shareWord, deleteWord)
                        val measurer = rememberTextMeasurer()
                        val density = LocalDensity.current
                        // Beside its icon a word stays on one line; under it, a word with a space may break there, so only its
                        // longest part has to fit the slot.
                        val widths = remember(words, layout.compact, density) {
                            words.map { w ->
                                val shown = if (layout.compact) listOf(w) else w.split(' ')
                                shown.maxOf { part -> with(density) { measurer.measure(part, ViewerType.label, maxLines = 1).size.width.toDp().value } } + if (layout.compact) 26f else 0f
                            }
                        }
                        // All the words or none of them: a row never shows some, and never cuts one short.
                        val labels = Viewer.labelsFit(widths, maxWidth.value, extra = 17f)
                        val high = layout.toolbarHeight.dp
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            if (opened != Clip.Opened.Empty) Box(Modifier.weight(1f)) {
                                ToolButton(
                                    Icons.Outlined.Share, shareWord, stringResource(R.string.player_share), "share-video", Modifier.fillMaxWidth(),
                                    enabled = !busy, busy = working == Work.Share, showLabel = labels, beside = layout.compact, height = high,
                                ) { shareMenu = true }
                                // Always the same kind of control: a menu of two, the second waiting for marks.
                                DropdownMenu(shareMenu, { shareMenu = false }) {
                                    DropdownMenuItem(
                                        { Text(stringResource(R.string.player_share)) },
                                        { shareMenu = false; share(context, listOf(recording.uri), "video/mp4") }, Modifier.testTag("share-recording"),
                                    )
                                    DropdownMenuItem(
                                        { Text(stringResource(R.string.stills_share)) }, { shareMenu = false; shareFrames() },
                                        Modifier.testTag("share-frames"), enabled = clip != null && marks.size > 0,
                                    )
                                }
                            }
                            if (clip != null) {
                                ToolButton(
                                    Icons.Outlined.PushPin, markWord, stringResource(if (onMark >= 0) R.string.viewer_remove_mark else R.string.stills_mark),
                                    "mark", Modifier.weight(1f), selected = onMark >= 0, showLabel = labels, beside = layout.compact, height = high,
                                ) { mark() }
                                ToolButton(
                                    Icons.Outlined.PhotoCamera, frameWord, stringResource(R.string.viewer_save_frame), "save-frame", Modifier.weight(1f),
                                    enabled = !busy, busy = working == Work.Frame, showLabel = labels, beside = layout.compact, height = high,
                                ) { saveFrames(Work.Frame, listOf(if (playing) (playback.position() ?: at).coerceIn(0, duration) else at)) }
                                ToolButton(
                                    Icons.Outlined.ContentCut, trimWord, trimWord, "trim", Modifier.weight(1f),
                                    enabled = !busy, showLabel = labels, beside = layout.compact, height = high,
                                ) { enterTrim() }
                            }
                            // Delete stands apart from its neighbour, so a slip does not open it.
                            Spacer(Modifier.width(4.dp))
                            Box(Modifier.width(1.dp).height(24.dp).background(ViewerLook.Line))
                            Spacer(Modifier.width(12.dp))
                            ToolButton(
                                Icons.Outlined.Delete, deleteWord, stringResource(R.string.viewer_delete_confirm), "delete-recording", Modifier.weight(1f),
                                enabled = !busy, busy = deleter.busy, destructive = true, showLabel = labels, beside = layout.compact, height = high,
                            ) { pause(); deleter.ask(recording) }
                        }
                    }
                }
            }
        }

        // ---- the note: what just happened, floating under the top bar; it shows even with the controls away
        note?.let { text ->
            Box(
                Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).padding(top = (16 + layout.barHeight + 8).dp, start = 16.dp, end = 16.dp),
                contentAlignment = Alignment.TopCenter,
            ) {
                val shape = RoundedCornerShape(18.dp)
                Text(
                    text,
                    Modifier.widthIn(max = 420.dp).clip(shape).background(ViewerLook.Glass).border(1.dp, ViewerLook.GlassEdge, shape)
                        .clickable { note = null }.padding(horizontal = 14.dp, vertical = 8.dp)
                        .testTag("player-message").semantics { liveRegion = LiveRegionMode.Polite },
                    color = ViewerLook.Text, style = ViewerType.sub, maxLines = if (layout.compact) 2 else 3, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center,
                )
            }
        }
    }

    DeleteDialog(deleter, marks = marks.size > 0, tag = "confirm-delete")
}

/** In place of the picture, when there is none to show: what is wrong, and what can still be done. */
@Composable
private fun Unplayable(@androidx.annotation.StringRes title: Int, @androidx.annotation.StringRes help: Int?, modifier: Modifier) {
    Column(
        modifier.widthIn(max = 320.dp).padding(24.dp).testTag("player-unplayable"),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(Icons.Outlined.VideocamOff, null, Modifier.size(28.dp), tint = ViewerLook.Muted)
        Text(stringResource(title), color = ViewerLook.Text, style = TextStyle(fontSize = 17.sp, fontWeight = FontWeight.SemiBold), textAlign = TextAlign.Center)
        if (help != null) Text(stringResource(help), color = ViewerLook.Muted, style = ViewerType.sub, textAlign = TextAlign.Center)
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
