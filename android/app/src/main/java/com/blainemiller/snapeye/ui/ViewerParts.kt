package com.blainemiller.snapeye.ui

import android.content.Context
import android.content.IntentSender
import android.graphics.drawable.ColorDrawable
import android.net.Uri
import android.os.Build
import android.text.format.DateUtils
import android.view.Gravity
import android.view.ViewGroup
import android.view.WindowManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.AlertDialogDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.capture.Library
import com.blainemiller.snapeye.capture.Recording
import com.blainemiller.snapeye.capture.Removal
import com.blainemiller.snapeye.capture.Stamp
import com.blainemiller.snapeye.capture.Thumbs
import com.blainemiller.snapeye.capture.TrimRange
import com.blainemiller.snapeye.capture.Viewer
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The recording viewer's look: the Studio's dark, teal language (design/RECORDING-VIEWER.md, section 1; the
 * same values as the Studio palette on the other platforms). The viewer is always dark.
 */
internal object ViewerLook {
    val Accent = Color(0xFF2DD4BF)
    val AccentDim = Color(0xFF1C8F82)
    val OnAccent = Color(0xFF04201D)
    val AccentSoft = Color(0x292DD4BF)
    /** Dark enough that the words stay readable over a white picture too (there is no blur behind a panel here). */
    val Glass = Color(0xE00E1018)
    val GlassEdge = Color(0x14FFFFFF)
    val Surface2 = Color(0xFF1F2332)
    val Line = Color(0xFF2A2F42)
    val Text = Color(0xFFECEEF7)
    val Muted = Color(0xFF9AA0B8)
    val LiveText = Color(0xFFFF5A64)
    val Edge = Color(0xCC05060A)
    val Dim = Color(0x99000000)

    /** How long the floating note stays. Tests hold it for good, so they never race a timer. */
    @Volatile var noteMs: Long = 5_000

    /** A recording opened to watch plays by itself. Tests open on the poster and press Play themselves. */
    @Volatile var playsOnOpen: Boolean = true
}

/** The one glass recipe: a dark, see-through panel with a faint edge. It also swallows taps, so they do not reach the picture behind. */
internal fun Modifier.viewerGlass(radius: Dp = 20.dp): Modifier {
    val shape = RoundedCornerShape(radius)
    return this.clip(shape).background(ViewerLook.Glass).border(1.dp, ViewerLook.GlassEdge, shape).pointerInput(Unit) { detectTapGestures { } }
}

/**
 * A quiet toolbar button: an icon over (or beside) a short word, or the icon alone. What it says to a screen
 * reader is always the full [description]. [selected] is the accent-soft state; [destructive] the one red tier.
 */
@Composable
internal fun ToolButton(
    icon: ImageVector, label: String, description: String, tag: String, modifier: Modifier = Modifier,
    enabled: Boolean = true, busy: Boolean = false, selected: Boolean = false, destructive: Boolean = false,
    showLabel: Boolean = true, beside: Boolean = false, height: Dp = 52.dp, onClick: () -> Unit,
) {
    val tint = if (destructive) ViewerLook.LiveText else if (selected) ViewerLook.Accent else ViewerLook.Text
    val shape = RoundedCornerShape(10.dp)
    Box(
        // A minimum, not a fixed height: at a large text size a two-line word needs more than the row's usual height.
        modifier.heightIn(min = height).clip(shape)
            .then(if (selected) Modifier.background(ViewerLook.AccentSoft).border(1.dp, ViewerLook.Accent, shape) else Modifier)
            .clickable(enabled = enabled && !busy, role = Role.Button, onClick = onClick)
            .alpha(if (enabled || busy) 1f else 0.45f)
            .testTag(tag)
            .semantics { contentDescription = description },
        contentAlignment = Alignment.Center,
    ) {
        val mark: @Composable () -> Unit = {
            if (busy) CircularProgressIndicator(Modifier.size(18.dp), color = tint, strokeWidth = 2.dp)
            else Icon(icon, null, Modifier.size(20.dp), tint = tint)
        }
        // A word that does not fit its slot on a narrow screen breaks at its space ("Save" over "frame") rather than being left out.
        val word: @Composable () -> Unit = {
            if (beside) Text(label, color = tint, style = ViewerType.label, maxLines = 1, softWrap = false)
            else Text(label, color = tint, style = ViewerType.label, maxLines = 2, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        }
        when {
            !showLabel -> mark()
            beside -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) { mark(); word() }
            else -> Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(3.dp)) { mark(); word() }
        }
    }
}

internal object ViewerType {
    val label = TextStyle(fontSize = 11.sp, fontWeight = FontWeight.Medium, lineHeight = 13.sp)
    val time = TextStyle(fontSize = 13.sp, fontFeatureSettings = "tnum")
    val title = TextStyle(fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
    val sub = TextStyle(fontSize = 13.sp, fontFeatureSettings = "tnum")
}

/** A quiet round icon button, 44 dp at least. With [repeat], holding it repeats ten times a second after a short wait. */
@Composable
internal fun IconTool(
    icon: ImageVector, description: String, tag: String, modifier: Modifier = Modifier,
    enabled: Boolean = true, repeat: Boolean = false, press: () -> Unit,
) {
    val act by rememberUpdatedState(press)
    val scope = rememberCoroutineScope()
    val base = modifier.size(44.dp).clip(RoundedCornerShape(22.dp))
    val touch = if (!repeat) base.clickable(enabled = enabled, role = Role.Button, onClick = press)
    else base.pointerInput(enabled) {
        if (!enabled) return@pointerInput
        awaitEachGesture {
            awaitFirstDown().consume()
            act()
            val held: Job = scope.launch { delay(400); while (true) { act(); delay(100) } }
            waitForUpOrCancellation()?.consume()
            held.cancel()
        }
    }.semantics { role = Role.Button; onClick { if (enabled) act(); enabled } }
    Box(
        touch.alpha(if (enabled) 1f else 0.45f).testTag(tag).semantics { contentDescription = description },
        contentAlignment = Alignment.Center,
    ) { Icon(icon, null, Modifier.size(22.dp), tint = ViewerLook.Text) }
}

/**
 * The filmstrip: the recording's own pictures from start to end, the playhead, a tick for each mark, and in
 * Trim mode the two handles. Time runs left to right in every layout direction. The timeline is inset by a
 * handle's width at each end in every mode, so a handle never covers a picture it keeps and nothing moves
 * on entering Trim. All the arithmetic is [Viewer]'s.
 */
@Composable
internal fun Filmstrip(
    modifier: Modifier,
    durationMs: Long, positionMs: Long, marks: List<Long>, tiles: List<ImageBitmap?>,
    trim: TrimRange?, active: Viewer.Handle, enabled: Boolean,
    positionLabel: String, positionValue: String, markLabels: List<String>,
    trimStartLabel: String, trimEndLabel: String,
    onScrub: (Long) -> Unit, onMark: (Long) -> Unit,
    onHandle: (Viewer.Handle, Long) -> Unit, onHandleDone: (Viewer.Handle) -> Unit,
) {
    val trimNow by rememberUpdatedState(trim)
    val marksNow by rememberUpdatedState(marks)
    val scrub by rememberUpdatedState(onScrub)
    val jump by rememberUpdatedState(onMark)
    val handleMoved by rememberUpdatedState(onHandle)
    val handleDone by rememberUpdatedState(onHandleDone)

    BoxWithConstraints(
        modifier
            .testTag("scrub")
            .semantics {
                contentDescription = positionLabel
                stateDescription = positionValue
                progressBarRangeInfo = ProgressBarRangeInfo(positionMs.toFloat().coerceIn(0f, durationMs.toFloat()), 0f..durationMs.toFloat())
                setProgress { to -> if (enabled) scrub(to.toLong()); enabled }
            }
            .pointerInput(durationMs, enabled) {
                if (!enabled) return@pointerInput
                val inset = Viewer.INSET.dp.toPx()
                awaitEachGesture {
                    val down = awaitFirstDown()
                    down.consume()
                    val width = size.width.toFloat()
                    fun timeAt(x: Float) = Viewer.time(x, durationMs, width, inset)
                    var handle: Viewer.Handle? = null
                    var either = false
                    trimNow?.let { t ->
                        val pick = Viewer.pick(
                            down.position.x, Viewer.x(t.start, durationMs, width, inset), Viewer.x(t.end, durationMs, width, inset), Viewer.REACH.dp.toPx(),
                        )
                        when (pick) {
                            Viewer.Pick.Start -> handle = Viewer.Handle.Start
                            Viewer.Pick.End -> handle = Viewer.Handle.End
                            Viewer.Pick.Either -> either = true
                            Viewer.Pick.None -> {}
                        }
                    }
                    if (handle == null && !either) scrub(timeAt(down.position.x))
                    var moved = false
                    var lastX = down.position.x
                    while (true) {
                        val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                        if (!change.pressed) break
                        lastX = change.position.x
                        val dx = lastX - down.position.x
                        if (!moved && abs(dx) > viewConfiguration.touchSlop) moved = true
                        if (moved && either) { handle = if (dx < 0) Viewer.Handle.Start else Viewer.Handle.End; either = false }
                        val h = handle
                        if (moved) { if (h != null) handleMoved(h, timeAt(lastX)) else scrub(timeAt(lastX)) }
                        change.consume()
                    }
                    val h = handle
                    if (h != null) handleDone(h)
                    else if (!moved && trimNow == null) {
                        // A tap (not a drag) near a tick means that mark, exactly.
                        Viewer.snap(lastX, marksNow, durationMs, width, inset, Viewer.SNAP.dp.toPx())?.let { jump(it) }
                    }
                }
            },
    ) {
        val width = constraints.maxWidth.toFloat()
        val density = androidx.compose.ui.platform.LocalDensity.current
        val inset = with(density) { Viewer.INSET.dp.toPx() }
        // Present once every picture of the strip is in: a test (and a gallery picture) waits for it.
        if (tiles.isNotEmpty() && tiles.all { it != null }) Box(Modifier.size(1.dp).testTag("tiles-loaded"))
        Row(Modifier.fillMaxSize().padding(horizontal = Viewer.INSET.dp).clip(RoundedCornerShape(10.dp)).background(ViewerLook.Surface2).border(1.dp, ViewerLook.Line, RoundedCornerShape(10.dp))) {
            for (tile in tiles) Box(Modifier.weight(1f).fillMaxHeight()) {
                if (tile != null) Image(tile, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            }
        }
        Canvas(Modifier.fillMaxSize()) {
            val h = size.height
            val line = 3.dp.toPx()
            val edge = 1.dp.toPx()
            fun xOf(ms: Long) = Viewer.x(ms, durationMs, size.width, inset)
            // Marks: teal with a dark edge, so they read over light and dark pictures alike.
            val tickAlpha = if (trim == null) 1f else 0.4f
            for (ms in marks) {
                val x = xOf(ms)
                drawRect(ViewerLook.Edge.copy(alpha = ViewerLook.Edge.alpha * tickAlpha), Offset(x - line / 2 - edge, 0f), Size(line + 2 * edge, h))
                drawRect(ViewerLook.Accent.copy(alpha = tickAlpha), Offset(x - line / 2, 0f), Size(line, h))
                if (trim == null) {
                    drawCircle(ViewerLook.Edge, 4.dp.toPx() + edge, Offset(x, -3.dp.toPx()))
                    drawCircle(ViewerLook.Accent, 4.dp.toPx(), Offset(x, -3.dp.toPx()))
                }
            }
            if (trim != null) {
                val a = xOf(trim.start)
                val b = xOf(trim.end)
                // What is cut away is dimmed; what is kept is framed.
                if (a > inset) drawRect(ViewerLook.Dim, Offset(inset, 0f), Size(a - inset, h))
                if (b < size.width - inset) drawRect(ViewerLook.Dim, Offset(b, 0f), Size(size.width - inset - b, h))
                drawRect(ViewerLook.Accent, Offset(a, 0f), Size((b - a).coerceAtLeast(0f), line))
                drawRect(ViewerLook.Accent, Offset(a, h - line), Size((b - a).coerceAtLeast(0f), line))
                val grip = Size(2.dp.toPx(), 14.dp.toPx())
                val round = CornerRadius(6.dp.toPx())
                for (side in Viewer.Handle.entries) {
                    val left = if (side == Viewer.Handle.Start) a - inset else b
                    drawRoundRect(if (side == active) ViewerLook.Accent else ViewerLook.AccentDim, Offset(left, 0f), Size(inset, h), round)
                    drawRect(if (side == active) Color.White else ViewerLook.OnAccent, Offset(left + (inset - grip.width) / 2, (h - grip.height) / 2), grip)
                }
            }
            // The playhead: white with a dark edge, a little taller than the strip.
            val x = xOf(positionMs)
            val over = 4.dp.toPx()
            drawRect(ViewerLook.Edge, Offset(x - line / 2 - edge, -over - edge), Size(line + 2 * edge, h + 2 * over + 2 * edge))
            drawRect(Color.White, Offset(x - line / 2, -over), Size(line, h + 2 * over))
        }
        // The ticks and handles as things a screen reader (and a test) can find and act on. They take no
        // touches of their own: a touch belongs to the strip, which knows what is nearest.
        if (trim == null) {
            for ((i, ms) in marks.withIndex()) Box(
                Modifier
                    .offset { IntOffset((Viewer.x(ms, durationMs, width, inset) - 14.dp.toPx()).roundToInt(), 0) }
                    .width(28.dp).fillMaxHeight().testTag("mark-$i")
                    .semantics { contentDescription = markLabels.getOrElse(i) { "" }; role = Role.Button; onClick { jump(ms); true } },
            )
        } else {
            for (side in Viewer.Handle.entries) {
                val at = if (side == Viewer.Handle.Start) trim.start else trim.end
                Box(
                    Modifier
                        .offset { IntOffset((Viewer.x(at, durationMs, width, inset) - 22.dp.toPx()).roundToInt(), 0) }
                        .width(44.dp).fillMaxHeight().testTag(if (side == Viewer.Handle.Start) "trim-start" else "trim-end")
                        .semantics {
                            contentDescription = if (side == Viewer.Handle.Start) trimStartLabel else trimEndLabel
                            stateDescription = Viewer.clock(at)
                            progressBarRangeInfo = ProgressBarRangeInfo(at.toFloat(), 0f..durationMs.toFloat())
                            setProgress { to -> handleMoved(side, to.toLong()); handleDone(side); true }
                        },
                )
            }
        }
    }
}

// ---- words for a recording

internal fun shortTitle(context: Context, r: Recording): String = when (val t = Viewer.title(r.name)) {
    Viewer.Title.ScreenRecording -> context.getString(R.string.viewer_screen_recording)
    Viewer.Title.TrimmedCopy -> context.getString(R.string.viewer_trimmed_copy)
    is Viewer.Title.Other -> t.name
}

internal fun dateText(context: Context, r: Recording): String =
    DateUtils.formatDateTime(context, r.addedSec * 1000, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_MONTH)

/** "5 Dec, 3:14 PM · 0:42": the length is what tells two recordings from the same minute apart. */
internal fun dateAndLength(context: Context, r: Recording, durationMs: Long = r.durationMs): String =
    context.getString(R.string.viewer_date_length, dateText(context, r), Viewer.clock(durationMs, tenths = false))

/** How the delete question names a recording: a description without quotation marks, or a person's own file name in them. */
internal fun describe(context: Context, r: Recording): String {
    // When it was made and how long it is: two made in one minute differ by length.
    val `when` = if (r.durationMs > 0) context.getString(R.string.viewer_when, dateText(context, r), Viewer.clock(r.durationMs, tenths = false)) else dateText(context, r)
    return when (val t = Viewer.title(r.name)) {
        is Viewer.Title.Other -> context.getString(R.string.viewer_quoted, t.name)
        Viewer.Title.ScreenRecording -> context.getString(R.string.viewer_described_screen, `when`)
        Viewer.Title.TrimmedCopy -> context.getString(R.string.viewer_described_trimmed, `when`)
    }
}

/** The open recording survives a turn of the device. */
internal val RecordingSaver = listSaver<Recording?, Any>(
    save = { r -> if (r == null) emptyList() else listOf(r.uri.toString(), r.name, r.durationMs, r.addedSec, r.sizeBytes, r.modifiedSec) },
    restore = { l ->
        if (l.size < 6) null
        else Recording(Uri.parse(l[0] as String), l[1] as String, l[2] as Long, l[3] as Long, l[4] as Long, l[5] as Long)
    },
)

// ---- delete

/**
 * Delete, the same from the viewer and from the list. The question is bound to the recording itself (its
 * gallery address and what it measured when asked), never to a row's place in a list, so a list that changes
 * while the question is up cannot redirect it. Nothing is removed before [confirm].
 */
internal class Deleter(private val context: Context, private val scope: CoroutineScope, private val done: (Recording, Boolean) -> Unit) {
    class Asked(val recording: Recording, val stamp: Stamp?)

    var asking by mutableStateOf<Asked?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    internal var consent: ((IntentSender) -> Unit)? = null
    private var waiting: Recording? = null

    fun ask(r: Recording) {
        if (busy || asking != null) return
        scope.launch {
            val stamp = withContext(Dispatchers.IO) { runCatching { Library(context.contentResolver).stamp(r.uri) }.getOrNull() }
            // State is written on the main thread, so the question is composed there (never on a worker).
            withContext(Dispatchers.Main) { asking = Asked(r, stamp) }
        }
    }

    fun cancel() { asking = null }

    fun confirm() {
        val asked = asking ?: return
        asking = null
        busy = true
        scope.launch {
            val r = asked.recording
            val result = withContext(Dispatchers.IO) { Library(context.contentResolver).remove(r.uri, asked.stamp) }
            withContext(Dispatchers.Main) { when (result) {
                Removal.Done -> finish(r, true)
                is Removal.NeedsConsent -> {
                    // The system asks the person itself; only its yes is a delete.
                    val launch = consent
                    waiting = r
                    if (launch == null || runCatching { launch(result.sender) }.isFailure) { waiting = null; finish(r, false) }
                }
                Removal.Changed, Removal.Failed -> finish(r, false)
            } }
        }
    }

    fun answered(ok: Boolean) {
        val r = waiting ?: return
        waiting = null
        scope.launch { finish(r, ok) }
    }

    private suspend fun finish(r: Recording, ok: Boolean) {
        if (ok) withContext(Dispatchers.IO) { runCatching { Thumbs.remove(context.cacheDir, r.key) } }
        withContext(Dispatchers.Main) {
            busy = false
            done(r, ok)
        }
    }
}

@Composable
internal fun rememberDeleter(done: (Recording, Boolean) -> Unit): Deleter {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val result by rememberUpdatedState(done)
    val deleter = remember { Deleter(context.applicationContext, scope) { r, ok -> result(r, ok) } }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) { deleter.answered(it.resultCode == android.app.Activity.RESULT_OK) }
    SideEffect { deleter.consent = { sender -> launcher.launch(IntentSenderRequest.Builder(sender).build()) } }
    return deleter
}

/** The question before a delete: what goes, what stays, and that it cannot be undone. Cancel is the safe way out. */
@Composable
internal fun DeleteDialog(deleter: Deleter, marks: Boolean, tag: String, inViewer: Boolean = true) {
    val asked = deleter.asking ?: return
    val context = LocalContext.current
    val text = stringResource(R.string.player_delete_text, describe(context, asked.recording)) +
        if (marks) " " + stringResource(R.string.viewer_delete_marks) else ""
    // From the viewer, in its own dark look: Cancel in the teal accent (the safe way out), the one red word for the delete itself.
    // From the list, which is the app's own light page, in that page's look.
    AlertDialog(
        onDismissRequest = { deleter.cancel() },
        containerColor = if (inViewer) ViewerLook.Surface2 else AlertDialogDefaults.containerColor,
        titleContentColor = if (inViewer) ViewerLook.Text else AlertDialogDefaults.titleContentColor,
        textContentColor = if (inViewer) ViewerLook.Text else AlertDialogDefaults.textContentColor,
        title = { Text(stringResource(R.string.player_delete_title)) },
        text = { Text(text, Modifier.testTag("delete-text")) },
        confirmButton = {
            TextButton({ deleter.confirm() }, Modifier.testTag(tag), colors = ButtonDefaults.textButtonColors(contentColor = if (inViewer) ViewerLook.LiveText else MaterialTheme.colorScheme.error)) {
                Text(stringResource(R.string.viewer_delete_confirm))
            }
        },
        dismissButton = {
            TextButton({ deleter.cancel() }, Modifier.testTag("cancel-delete"), colors = ButtonDefaults.textButtonColors(contentColor = if (inViewer) ViewerLook.Accent else androidx.compose.ui.graphics.Color.Unspecified)) {
                Text(stringResource(R.string.cancel))
            }
        },
    )
}

/**
 * Whether the viewer's window is the whole screen, the picture running under the system's bars. On older
 * systems a dialog's content can be no larger than the app's area between the bars, so there the window is
 * that area, the bars stay, and everything behind the window (the strips under the bars too) is black.
 */
internal val viewerOwnsTheEdges: Boolean get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM

/**
 * The viewer's own window over the app, so the app's tab bar is covered and the picture has all the room
 * there is. Bars are hidden through this window, never the activity's.
 */
@Composable
internal fun ViewerDialog(onClose: () -> Unit, content: @Composable () -> Unit) {
    val edges = viewerOwnsTheEdges
    Dialog(onClose, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = !edges, dismissOnClickOutside = false)) {
        val view = LocalView.current
        val window = (view.parent as? DialogWindowProvider)?.window
        SideEffect {
            window?.let { w ->
                w.setBackgroundDrawable(ColorDrawable(android.graphics.Color.BLACK))
                if (edges) {
                    w.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
                    w.setDimAmount(0f)
                    w.addFlags(WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN)
                    val p = w.attributes
                    if (p.layoutInDisplayCutoutMode != WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS ||
                        p.fitInsetsTypes != 0 || p.gravity != Gravity.FILL
                    ) {
                        p.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                        p.fitInsetsTypes = 0
                        p.gravity = Gravity.FILL
                        w.attributes = p
                    }
                } else {
                    w.addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
                    w.setDimAmount(1f)
                }
                WindowCompat.getInsetsController(w, view).apply { isAppearanceLightStatusBars = false; isAppearanceLightNavigationBars = false }
            }
        }
        content()
    }
}
