package com.blainemiller.snapeye.ui

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.os.Build
import android.view.WindowManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Cameraswitch
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.DarkMode
import androidx.compose.material.icons.outlined.FitScreen
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.Mic
import androidx.compose.material.icons.outlined.PlayCircle
import androidx.compose.material.icons.outlined.QrCodeScanner
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.Videocam
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.max
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.camera.CameraLayout
import com.blainemiller.snapeye.camera.Lens
import com.blainemiller.snapeye.camera.Lenses
import com.blainemiller.snapeye.camera.LinkPhase
import com.blainemiller.snapeye.camera.PhoneCameraService
import com.blainemiller.snapeye.camera.PhoneLink
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import org.webrtc.RendererCommon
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

/** The camera screen's colours: the Studio language (design/STUDIO-POLISH.md), always dark, one teal accent. */
private object Cam {
    val Picture = Color(0xFF05060A)
    val Surface = Color(0xFF161925)
    val Line = Color(0xFF2A2F42)
    val Text = Color(0xFFECEEF7)
    val Muted = Color(0xFF9AA0B8)
    val Accent = Color(0xFF2DD4BF)
    val OnAccent = Color(0xFF04201D)
    val AccentSoft = Color(0xFF2DD4BF).copy(alpha = 0.16f)
    val Live = Color(0xFFD6303A)
    val LiveText = Color(0xFFFF5A64)
    val Info = Color(0xFF6DB6FF)
    val Glass = Color.Black.copy(alpha = 0.45f)
    val GlassLine = Color.White.copy(alpha = 0.16f)
}

// Sizes of the control edge (design/CAMERA-SCREEN.md 2.3 and 2.4).
private val ControlRowHeight = 100.dp
private val StripHeight = 44.dp
private val RoundSlot = 88.dp
private val SideSlot = 60.dp
private val StripColumnWidth = 112.dp
private val TopRow = 52.dp

/** Material's roles set to the camera screen's colours, so its fields and buttons are teal on dark too. */
@Composable
private fun CameraTheme(content: @Composable () -> Unit) {
    val base = MaterialTheme.colorScheme
    MaterialTheme(
        colorScheme = base.copy(
            primary = Cam.Accent, onPrimary = Cam.OnAccent, secondary = Cam.Accent, onSecondary = Cam.OnAccent,
            surface = Cam.Surface, onSurface = Cam.Text, onSurfaceVariant = Cam.Muted, outline = Color(0xFF3A4058),
            background = Cam.Picture, onBackground = Cam.Text, error = Cam.LiveText,
        ),
        content = content,
    )
}

/**
 * Use this phone as the camera and microphone of SnapEye on a computer or in a browser. Built like a camera
 * (design/CAMERA-SCREEN.md section 9.1): the picture fills the window, one edge holds the round control, the small
 * controls and the word strip that leads to the other screens, and the panels float over the picture. Nothing scrolls.
 * The camera itself lives in [PhoneCameraService]; this screen only shows it.
 */
@Composable
fun CameraScreen(
    onTab: (Tab) -> Unit = {},
    scan: @Composable (onResult: (String) -> Unit, onClose: () -> Unit) -> Unit = { _, _ -> },
) {
    val context = LocalContext.current
    val link by PhoneCameraService.link.collectAsState()
    var ask by remember { mutableStateOf(false) }
    // Which start the rationale is for: the real camera, or "Try it on this phone".
    var askTry by rememberSaveable { mutableStateOf(false) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { r ->
        if (r[Manifest.permission.CAMERA] == true && r[Manifest.permission.RECORD_AUDIO] == true) PhoneCameraService.start(context, tryHere = askTry)
    }
    fun begin(tryHere: Boolean) {
        askTry = tryHere
        val missing = needed().filter { ContextCompat.checkSelfPermission(context, it) != PackageManager.PERMISSION_GRANTED }
        if (missing.isEmpty()) PhoneCameraService.start(context, tryHere = tryHere) else ask = true
    }
    if (ask) Rationale(
        stringResource(R.string.camera_rationale_title),
        stringResource(R.string.camera_rationale),
        onContinue = { ask = false; launcher.launch(needed()) }, onCancel = { ask = false },
    )
    val prefs = remember { context.getSharedPreferences("camera", Context.MODE_PRIVATE) }
    var fit by remember { mutableStateOf(prefs.getBoolean("fit", false)) }
    var dim by remember { mutableStateOf(false) }
    // While the camera is on the screen stays on, as in a camera: a phone on a stand must not lock itself.
    val view = LocalView.current
    val on = link != null
    DisposableEffect(on) {
        view.keepScreenOn = on
        onDispose { view.keepScreenOn = false }
    }

    CameraTheme {
        BoxWithConstraints(Modifier.fillMaxSize().background(Cam.Picture).testTag("camera-root")) {
            val edge = CameraLayout.controlEdge(maxWidth.value, maxHeight.value)
            val l = link
            if (l == null) Viewfinder() else key(l) { Picture(l, fit) }
            Scrims(edge)
            if (l == null) Idle(edge, onTab, start = { begin(false) }, tryHere = { begin(true) })
            else key(l) {
                Live(
                    l, edge, onTab, scan, fit,
                    onFit = { fit = it; prefs.edit().putBoolean("fit", it).apply() },
                    dim = dim, onDim = { dim = it },
                )
            }
            if (dim && l != null) DimOverlay { dim = false }
        }
    }
    LaunchedEffect(on) { if (!on) dim = false }
}

/** The window minus the system bars and the camera hole; the controls stay inside it, the picture does not. */
@Composable
private fun safe() = WindowInsets.systemBars.union(WindowInsets.displayCutout)

/** The dark viewfinder before the camera is on, with a faint grid of thirds so it reads as a camera at rest. */
@Composable
private fun Viewfinder() {
    val label = stringResource(R.string.camera_picture)
    Canvas(Modifier.fillMaxSize().testTag("camera-preview").semantics { contentDescription = label }) {
        val line = Color.White.copy(alpha = 0.08f)
        for (i in 1..2) {
            drawLine(line, Offset(size.width * i / 3f, 0f), Offset(size.width * i / 3f, size.height), 1f)
            drawLine(line, Offset(0f, size.height * i / 3f), Offset(size.width, size.height * i / 3f), 1f)
        }
    }
}

/**
 * The live picture, the whole window. It is already upright: the frames carry the turn from the phone's own sensor
 * (Upright.kt) and the renderer applies it. Fill crops to the window; Fit shows exactly what the computer gets.
 * The front camera is mirrored here only, never in what is sent.
 */
@Composable
private fun Picture(l: PhoneLink, fit: Boolean) {
    val phase by l.phase.collectAsState()
    val front by l.isFront.collectAsState()
    var aspect by remember { mutableFloatStateOf(0f) }
    val label = stringResource(R.string.camera_picture)
    BoxWithConstraints(Modifier.fillMaxSize().testTag("camera-preview").semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
        val shape = if (fit && aspect > 0f) CameraLayout.fitted(maxWidth.value, maxHeight.value, aspect).let { (w, h) -> Modifier.size(w.dp, h.dp) }
        else Modifier.fillMaxSize()
        AndroidView(
            factory = { c ->
                SurfaceViewRenderer(c).apply {
                    init(l.eglBase.eglBaseContext, object : RendererCommon.RendererEvents {
                        override fun onFirstFrameRendered() = Unit
                        override fun onFrameResolutionChanged(videoWidth: Int, videoHeight: Int, rotation: Int) {
                            val next = CameraLayout.uprightAspect(videoWidth, videoHeight, rotation) ?: return
                            post { aspect = next }
                        }
                    })
                    setEnableHardwareScaler(true)
                    setScalingType(RendererCommon.ScalingType.SCALE_ASPECT_FILL)
                }
            },
            modifier = shape,
            onRelease = { v -> l.videoTrack?.removeSink(v); v.release() },
        ) { v ->
            v.setMirror(front)
            // Reading the phase makes this run again once the camera has started and there is a track to show.
            if (phase != LinkPhase.Idle) l.videoTrack?.addSink(v)
        }
    }
}

/** Shade under the controls and the status line so white controls read over any picture. Drawing only. */
@Composable
private fun Scrims(edge: CameraLayout.Edge) {
    val shade = Color.Black.copy(alpha = 0.55f)
    Box(Modifier.fillMaxSize().clearAndSetSemantics {}) {
        Box(Modifier.align(Alignment.TopCenter).fillMaxWidth().height(110.dp).background(Brush.verticalGradient(listOf(shade, Color.Transparent))))
        if (edge == CameraLayout.Edge.Bottom) {
            Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(200.dp).background(Brush.verticalGradient(listOf(Color.Transparent, shade))))
        } else {
            val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
            val colours = if (rtl) listOf(shade, Color.Transparent) else listOf(Color.Transparent, shade)
            Box(Modifier.align(Alignment.CenterEnd).fillMaxHeight().width(280.dp).background(Brush.horizontalGradient(colours)))
        }
    }
}

/** What the control edge takes from the window, so panels are laid out beside it and can never cover a control. */
private fun edgeExtent(edge: CameraLayout.Edge, heightDp: Float): Dp =
    if (edge == CameraLayout.Edge.Bottom) ControlRowHeight + StripHeight
    else (if (CameraLayout.sideInPairs(heightDp)) SideSlot * 2 else RoundSlot) + StripColumnWidth

/**
 * The fixed parts and the free area for a panel, inside the safe area. [round] is the round control; [flip], [fit],
 * [mic] and [dim] are the four small slots (null leaves a slot empty, so nothing moves between states).
 */
@Composable
private fun Frame(
    edge: CameraLayout.Edge,
    onTab: (Tab) -> Unit,
    pill: @Composable () -> Unit,
    round: @Composable () -> Unit,
    flip: (@Composable () -> Unit)?,
    fit: (@Composable () -> Unit)?,
    mic: (@Composable () -> Unit)?,
    dim: (@Composable () -> Unit)?,
    content: @Composable (maxHeight: Dp) -> Unit,
) {
    val density = LocalDensity.current
    BoxWithConstraints(Modifier.fillMaxSize().windowInsetsPadding(safe()).padding(8.dp)) {
        val extent = edgeExtent(edge, maxHeight.value)
        val alongBottom = edge == CameraLayout.Edge.Bottom
        val pairs = CameraLayout.sideInPairs(maxHeight.value)
        // The keyboard covers the bottom of the window: the panel's free area ends above it, the controls stay put.
        val keyboard = with(density) { (WindowInsets.ime.getBottom(density) - WindowInsets.systemBars.getBottom(density)).coerceAtLeast(0).toDp() }
        Box(Modifier.align(Alignment.TopCenter).fillMaxWidth().padding(end = if (alongBottom) 0.dp else extent).padding(horizontal = 8.dp).height(44.dp), contentAlignment = Alignment.Center) { pill() }
        if (alongBottom) {
            Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().testTag("camera-controls"), horizontalAlignment = Alignment.CenterHorizontally) {
                Row(Modifier.widthIn(max = 420.dp).fillMaxWidth().height(ControlRowHeight), verticalAlignment = Alignment.CenterVertically) {
                    for (slot in listOf(dim, mic)) Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { slot?.invoke() }
                    Box(Modifier.width(RoundSlot), contentAlignment = Alignment.Center) { round() }
                    for (slot in listOf(fit, flip)) Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { slot?.invoke() }
                }
                ModeStrip(vertical = false, onTab = onTab)
            }
        } else {
            Row(Modifier.align(Alignment.CenterEnd).fillMaxHeight(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.testTag("camera-controls"), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                    if (pairs) {
                        Row { Slot(flip); Slot(fit) }
                        Box(Modifier.width(SideSlot * 2).height(RoundSlot + 12.dp), contentAlignment = Alignment.Center) { round() }
                        Row { Slot(mic); Slot(dim) }
                    } else {
                        Slot(flip); Slot(fit)
                        Box(Modifier.width(RoundSlot).height(RoundSlot + 12.dp), contentAlignment = Alignment.Center) { round() }
                        Slot(mic); Slot(dim)
                    }
                }
                ModeStrip(vertical = true, onTab = onTab)
            }
        }
        BoxWithConstraints(
            Modifier.fillMaxSize().padding(
                top = TopRow,
                bottom = if (alongBottom) max(extent + 8.dp, keyboard) else keyboard,
                end = if (alongBottom) 0.dp else extent + 8.dp,
            ),
        ) { content(maxHeight) }
    }
}

@Composable
private fun Slot(item: (@Composable () -> Unit)?) {
    Box(Modifier.width(SideSlot).height(64.dp), contentAlignment = Alignment.Center) { item?.invoke() }
}

/** The first screen: the camera is off until the person starts it (or tries it here). */
@Composable
private fun Idle(edge: CameraLayout.Edge, onTab: (Tab) -> Unit, start: () -> Unit, tryHere: () -> Unit) {
    Frame(
        edge, onTab, pill = {},
        round = { RoundControl(live = false, onClick = start) },
        flip = null, fit = null, mic = null, dim = null,
    ) { height ->
        Box(Modifier.fillMaxSize()) {
            Panel(Modifier.align(Alignment.TopCenter)) {
                // A short window drops the title first, then the helper; the try line and its button always stay.
                if (height >= 280.dp) Text(stringResource(R.string.camera_intro_title), fontSize = 17.sp, fontWeight = FontWeight.SemiBold, color = Cam.Text)
                if (height >= 200.dp) Text(stringResource(R.string.camera_intro), fontSize = 13.sp, lineHeight = 18.sp, color = Cam.Muted, modifier = Modifier.testTag("camera-intro"))
                Text(stringResource(R.string.camera_try_text), fontSize = 13.sp, lineHeight = 18.sp, color = Cam.Text)
                OutlinedButton(tryHere, Modifier.fillMaxWidth().heightIn(min = 44.dp).testTag("try-camera")) {
                    Icon(Icons.Outlined.PlayCircle, null, Modifier.size(18.dp)); Spacer(Modifier.width(8.dp))
                    Text(stringResource(R.string.camera_try), color = Cam.Text)
                }
            }
        }
    }
}

private fun lensName(l: Lens): Int = when (l) {
    Lens.Front -> R.string.lens_front
    Lens.Back -> R.string.lens_back
    Lens.UltraWide -> R.string.lens_ultra_wide
    Lens.Telephoto -> R.string.lens_telephoto
}

/** The camera is on: the picture, the controls, and the panel the moment calls for. */
@Composable
private fun Live(
    l: PhoneLink,
    edge: CameraLayout.Edge,
    onTab: (Tab) -> Unit,
    scan: @Composable (onResult: (String) -> Unit, onClose: () -> Unit) -> Unit,
    fit: Boolean,
    onFit: (Boolean) -> Unit,
    dim: Boolean,
    onDim: (Boolean) -> Unit,
) {
    val context = LocalContext.current
    val phase by l.phase.collectAsState()
    val previewOnly by l.previewOnly.collectAsState()
    val code by l.code.collectAsState()
    val connectOpen by l.connectOpen.collectAsState()
    val level by l.level.collectAsState()
    var scanning by rememberSaveable { mutableStateOf(false) }
    var micMenu by remember { mutableStateOf(false) }
    var lensMenu by remember { mutableStateOf(false) }
    if (scanning) scan({ t -> scanning = false; l.makeCode(t) }, { scanning = false })
    // A lost connection is never hidden behind the dimmed screen.
    LaunchedEffect(phase) { if (dim && phase != LinkPhase.Streaming && phase != LinkPhase.Lost) onDim(false) }

    Frame(
        edge, onTab,
        pill = { LivePill(phase, previewOnly) },
        round = { RoundControl(live = true, neutral = previewOnly) { PhoneCameraService.stop(context) } },
        flip = {
            // More than front and back: a menu of the lenses in place of Flip (one control, never both).
            val lenses = remember { l.lenses() }
            val chosen by l.lens.collectAsState()
            if (Lenses.offersChoice(lenses)) Box(contentAlignment = Alignment.TopCenter) {
                SideControl(Icons.Outlined.Cameraswitch, stringResource(R.string.camera_lens), stringResource(R.string.camera_lens_desc), "flip") { lensMenu = true }
                DropdownMenu(lensMenu, { lensMenu = false }) {
                    for ((i, o) in lenses.withIndex()) DropdownMenuItem(
                        text = { Text((if (o.name == chosen) "✓ " else "") + stringResource(lensName(o.lens))) },
                        onClick = { lensMenu = false; l.useLens(o.name) },
                        modifier = Modifier.testTag("lens-$i"),
                    )
                }
            } else SideControl(Icons.Outlined.Cameraswitch, stringResource(R.string.camera_flip), stringResource(R.string.camera_switch), "flip") { l.switchCamera() }
        },
        fit = { SideToggle(Icons.Outlined.FitScreen, stringResource(R.string.camera_fit), stringResource(R.string.camera_fit_desc), "camera-fit", fit, onFit) },
        mic = if (previewOnly) null else ({
            Box(contentAlignment = Alignment.TopCenter) {
                LevelRing(level)
                SideControl(Icons.Outlined.Mic, stringResource(R.string.camera_mic), stringResource(R.string.camera_mic_desc), "input-picker") { micMenu = true }
                InputMenu(micMenu, { micMenu = false }) { l.useInput(it) }
            }
        }),
        dim = if (previewOnly) null else ({
            SideControl(Icons.Outlined.DarkMode, stringResource(R.string.camera_dim), stringResource(R.string.camera_dim_desc), "camera-dim") { onDim(true) }
        }),
    ) { height ->
        Box(Modifier.fillMaxSize()) {
            val c = code
            val waiting = phase == LinkPhase.Connecting || phase == LinkPhase.Ready || phase == LinkPhase.Starting || phase == LinkPhase.Failed
            when {
                // Connected (or briefly reconnecting): only the picture and the controls.
                !waiting -> Unit
                c != null -> AnswerPanel(c, height, Modifier.align(Alignment.TopCenter))
                connectOpen -> ConnectPanel(l, height, Modifier.align(Alignment.TopCenter)) { scanning = true }
                // Where a panel would be, not on the row of controls: nothing crowds the round control.
                else -> Chip(Icons.Outlined.Link, stringResource(R.string.camera_connect_show), "show-connect", Modifier.align(Alignment.TopCenter)) { l.openConnect() }
            }
        }
    }
}

/** The floating card every panel uses. It never scrolls: what does not fit is left out by the panel itself. */
@Composable
private fun Panel(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier.widthIn(max = 420.dp).fillMaxWidth().clip(RoundedCornerShape(20.dp)).background(Cam.Surface.copy(alpha = 0.92f))
            .border(1.dp, Cam.Line, RoundedCornerShape(20.dp)).padding(16.dp).testTag("camera-panel"),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        content = content,
    )
}

/** The computer's link: typed, pasted or scanned; then the code is made. */
@Composable
private fun ConnectPanel(l: PhoneLink, height: Dp, modifier: Modifier = Modifier, onScan: () -> Unit) {
    val offer by l.offer.collectAsState()
    val error by l.error.collectAsState()
    val making by l.making.collectAsState()
    // Making the code puts the keyboard away, so the code and its QR are not hidden behind it.
    val focus = LocalFocusManager.current
    fun make() { focus.clearFocus(); l.makeCode(offer) }
    Panel(modifier) {
        if (height >= 230.dp) Text(stringResource(R.string.camera_connect), fontSize = 17.sp, fontWeight = FontWeight.SemiBold, color = Cam.Text)
        OutlinedTextField(
            offer, { l.setOffer(it) }, Modifier.fillMaxWidth().testTag("offer-field"),
            label = { Text(stringResource(R.string.camera_link_label)) }, singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Go), keyboardActions = KeyboardActions(onGo = { make() }),
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button({ make() }, Modifier.heightIn(min = 44.dp).testTag("make-code"), enabled = offer.isNotBlank() && !making) {
                Text(stringResource(R.string.camera_make_code))
            }
            OutlinedButton(onScan, Modifier.heightIn(min = 44.dp).testTag("scan-code")) {
                Icon(Icons.Outlined.QrCodeScanner, null, Modifier.size(18.dp)); Spacer(Modifier.width(8.dp))
                Text(stringResource(R.string.camera_scan), color = Cam.Text)
            }
        }
        error?.let { Text(it, color = Cam.LiveText, fontSize = 13.sp, maxLines = 3, overflow = TextOverflow.Ellipsis, modifier = Modifier.testTag("error")) }
    }
}

/** The code to carry back to the computer: as text to copy or share, and as a QR code for the computer to read. */
@Composable
private fun AnswerPanel(code: String, height: Dp, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val qr = remember(code) { qrOf(code) }
    val qrLabel = stringResource(R.string.camera_answer_qr)
    val share = stringResource(R.string.camera_share_code)
    BoxWithConstraints(modifier.widthIn(max = 560.dp)) {
        val beside = maxWidth >= 480.dp && height >= 190.dp
        val above = !beside && height >= 420.dp
        Panel(Modifier.widthIn(max = if (beside) 560.dp else 420.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                if (beside && qr != null) QrImage(qr, 150.dp, qrLabel)
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(stringResource(R.string.camera_put_code), fontSize = 13.sp, color = Cam.Text)
                    if (above && qr != null) Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { QrImage(qr, 160.dp, qrLabel) }
                    // The code as plain text (Copy, Share and the QR code carry it whole); a field would scroll.
                    Text(
                        code, Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(Cam.Picture.copy(alpha = 0.6f))
                            .padding(horizontal = 10.dp, vertical = 8.dp).testTag("answer-code"),
                        color = Cam.Text, fontSize = 12.sp, fontFamily = FontFamily.Monospace, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button({ copyToClipboard(context, code) }, Modifier.heightIn(min = 44.dp).testTag("copy")) {
                            Icon(Icons.Outlined.ContentCopy, null, Modifier.size(18.dp)); Spacer(Modifier.width(8.dp))
                            Text(stringResource(R.string.camera_copy))
                        }
                        OutlinedButton({
                            context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, code), share))
                        }, Modifier.heightIn(min = 44.dp).testTag("share-code")) {
                            Icon(Icons.Outlined.Share, null, Modifier.size(18.dp)); Spacer(Modifier.width(8.dp))
                            Text(stringResource(R.string.camera_share), color = Cam.Text)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun QrImage(qr: ImageBitmap, side: Dp, label: String) {
    Box(Modifier.size(side).clip(RoundedCornerShape(12.dp)).background(Color.White).padding(6.dp).testTag("answer-qr").semantics { contentDescription = label }) {
        Image(qr, null, Modifier.fillMaxSize(), filterQuality = FilterQuality.None)
    }
}

/** A QR code of [text], one pixel per module with a four-module quiet zone; null if it cannot be made. */
private fun qrOf(text: String): ImageBitmap? = runCatching {
    val m = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 0, 0, mapOf(EncodeHintType.MARGIN to 4, EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.L))
    val px = IntArray(m.width * m.height) { i -> if (m.get(i % m.width, i / m.width)) android.graphics.Color.BLACK else android.graphics.Color.WHITE }
    Bitmap.createBitmap(px, m.width, m.height, Bitmap.Config.ARGB_8888).asImageBitmap()
}.getOrNull()

/** The state, floating at the top: what the camera is doing, and in try mode that nothing is sent. */
@Composable
private fun LivePill(phase: LinkPhase, previewOnly: Boolean) {
    when {
        previewOnly -> Pill(stringResource(R.string.camera_sample_note), "sample-note", Cam.Info)
        // The words carry their own dot.
        phase == LinkPhase.Streaming -> Pill(stringResource(R.string.camera_sending), "sending", null, background = Cam.Live.copy(alpha = 0.85f))
        phase == LinkPhase.Failed -> Pill(stringResource(R.string.camera_pill_lost), "phase", Cam.LiveText)
        else -> Pill(stringResource(phaseText(phase)), "phase", if (phase == LinkPhase.Lost) Cam.LiveText else Cam.Accent)
    }
}

@Composable
private fun Pill(text: String, tag: String, dot: Color?, background: Color = Cam.Glass) {
    Row(
        Modifier.clip(RoundedCornerShape(50)).background(background).border(1.dp, Cam.GlassLine, RoundedCornerShape(50))
            .padding(horizontal = 12.dp, vertical = 6.dp).testTag(tag),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (dot != null) Box(Modifier.size(8.dp).clip(CircleShape).background(dot))
        Text(text, color = Cam.Text, fontSize = 12.sp, lineHeight = 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

/**
 * The one loud control: teal starts the camera, red stops it. Its caption is its name. [neutral]: a preview that sends
 * nothing (try mode) is left with a quiet control, not the red of a recording.
 */
@Composable
private fun RoundControl(live: Boolean, neutral: Boolean = false, onClick: () -> Unit) {
    val caption = stringResource(if (live) R.string.notif_stop else R.string.camera_start)
    val name = stringResource(if (live) R.string.camera_off else R.string.camera_start)
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Box(
            Modifier.size(76.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onClick)
                .semantics { contentDescription = name }.testTag(if (live) "stop-camera" else "start-camera"),
            contentAlignment = Alignment.Center,
        ) {
            Box(Modifier.size(72.dp).border(4.dp, Color.White, CircleShape))
            if (live && neutral) Box(Modifier.size(58.dp).clip(CircleShape).background(Cam.Surface), contentAlignment = Alignment.Center) {
                Icon(Icons.Outlined.Close, null, tint = Cam.Text, modifier = Modifier.size(26.dp))
            }
            else if (live) Box(Modifier.size(30.dp).clip(RoundedCornerShape(8.dp)).background(Cam.Live))
            else Box(Modifier.size(58.dp).clip(CircleShape).background(Cam.Accent), contentAlignment = Alignment.Center) {
                Icon(Icons.Outlined.Videocam, null, tint = Cam.OnAccent, modifier = Modifier.size(28.dp))
            }
        }
        Text(
            caption, color = Color.White, fontSize = 12.sp, lineHeight = 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis,
            // Wider than its slot if it must be: the neighbouring slots are empty or short.
            textAlign = TextAlign.Center, modifier = Modifier.wrapContentWidth(unbounded = true).widthIn(max = 180.dp).padding(top = 2.dp).clearAndSetSemantics {},
        )
    }
}

/** A small glass circle with a one-line caption under it: what it does is written, not only drawn. */
@Composable
private fun SideControl(icon: ImageVector, caption: String, description: String, tag: String, onClick: () -> Unit) {
    SideShape(icon, caption, on = false, Modifier.clickable(role = Role.Button, onClick = onClick).semantics { contentDescription = description }.testTag(tag))
}

/** The same, as a switch that stays lit while it is on. */
@Composable
private fun SideToggle(icon: ImageVector, caption: String, description: String, tag: String, on: Boolean, onChange: (Boolean) -> Unit) {
    SideShape(icon, caption, on, Modifier.toggleable(on, role = Role.Switch, onValueChange = onChange).semantics { contentDescription = description }.testTag(tag))
}

@Composable
private fun SideShape(icon: ImageVector, caption: String, on: Boolean, modifier: Modifier = Modifier) {
    Column(Modifier.width(SideSlot), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(
            Modifier.size(44.dp).clip(CircleShape).background(if (on) Cam.AccentSoft else Cam.Glass)
                .border(1.dp, if (on) Cam.Accent else Cam.GlassLine, CircleShape).then(modifier),
            contentAlignment = Alignment.Center,
        ) { Icon(icon, null, tint = if (on) Cam.Accent else Cam.Text, modifier = Modifier.size(20.dp)) }
        Text(
            caption, color = Cam.Text, fontSize = 11.sp, lineHeight = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center,
            modifier = Modifier.padding(top = 3.dp).clearAndSetSemantics {},
        )
    }
}

/** The microphone's real level as a ring around its button: teal, red near full scale. */
@Composable
private fun LevelRing(level: Float) {
    val v = level.coerceIn(0f, 1f)
    val description = stringResource(R.string.input_level)
    // 50 dp around the 44 dp circle, which sits at the top of its slot: the ring is lifted 3 dp to share its centre.
    Canvas(Modifier.offset(y = (-3).dp).size(50.dp).testTag("camera-level").semantics { contentDescription = description; progressBarRangeInfo = ProgressBarRangeInfo(v, 0f..1f) }) {
        val s = 3.dp.toPx()
        drawArc(
            if (v > 0.93f) Cam.LiveText else Cam.Accent, -90f, 360f * v, false,
            topLeft = Offset(s / 2, s / 2), size = Size(size.width - s, size.height - s), style = Stroke(width = s),
        )
    }
}

/** A quiet glass chip in the free area (try mode's way to a computer). */
@Composable
private fun Chip(icon: ImageVector, text: String, tag: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Row(
        modifier.heightIn(min = 44.dp).clip(RoundedCornerShape(50)).background(Cam.Glass).border(1.dp, Cam.GlassLine, RoundedCornerShape(50))
            .clickable(role = Role.Button, onClick = onClick).padding(horizontal = 16.dp, vertical = 10.dp).testTag(tag),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(icon, null, tint = Cam.Text, modifier = Modifier.size(18.dp))
        Text(text, color = Cam.Text, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
    }
}

/**
 * The app's four screens as words beside the round control, as a camera shows its modes. Tap a word, or drag along
 * the strip (40 dp a word); the picture itself takes no swipe, so a streaming phone is never sent away by accident.
 */
@Composable
private fun ModeStrip(vertical: Boolean, onTab: (Tab) -> Unit) {
    val step = with(LocalDensity.current) { 40.dp.toPx() }
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    var travel by remember { mutableFloatStateOf(0f) }
    fun settle() {
        val words = (-travel / step).toInt().coerceIn(0, Tab.entries.size - 1)
        travel = 0f
        if (words > 0) onTab(Tab.entries[words])
    }
    val label = stringResource(R.string.camera_screens)
    val drag = Modifier.pointerInput(vertical, rtl) {
        if (vertical) detectVerticalDragGestures(onDragEnd = { settle() }, onDragCancel = { travel = 0f }) { _, d -> travel += d }
        else detectHorizontalDragGestures(onDragEnd = { settle() }, onDragCancel = { travel = 0f }) { _, d -> travel += if (rtl) -d else d }
    }
    val words: @Composable () -> Unit = {
        for (t in Tab.entries) {
            val selected = t == Tab.Camera
            Box(
                Modifier.heightIn(min = 44.dp).then(if (vertical) Modifier.fillMaxWidth() else Modifier).clip(RoundedCornerShape(50))
                    .background(if (selected) Cam.AccentSoft else Color.Transparent)
                    .selectable(selected, role = Role.Tab) { onTab(t) }.padding(horizontal = 10.dp).testTag("tab-${t.name.lowercase()}"),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    stringResource(t.label), color = if (selected) Cam.Accent else Cam.Text.copy(alpha = 0.85f), fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold, maxLines = if (vertical) 2 else 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center,
                )
            }
        }
    }
    val group = Modifier.semantics { contentDescription = label }.selectableGroup().testTag("mode-strip").then(drag)
    if (vertical) Column(group.width(StripColumnWidth).padding(start = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) { words() }
    else Row(group.fillMaxWidth().height(StripHeight), horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) { words() }
}

/** Black over everything with the screen at its dimmest; the picture keeps going. One tap wakes it. */
@Composable
private fun DimOverlay(onWake: () -> Unit) {
    val view = LocalView.current
    DisposableEffect(Unit) {
        val window = (view.context as? Activity)?.window
        window?.let { w -> w.attributes = w.attributes.also { it.screenBrightness = 0.01f } }
        onDispose { window?.let { w -> w.attributes = w.attributes.also { it.screenBrightness = WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE } } }
    }
    Box(
        Modifier.fillMaxSize().background(Color.Black).clickable(role = Role.Button, onClick = onWake).testTag("dim-overlay"),
        contentAlignment = Alignment.Center,
    ) { Text(stringResource(R.string.camera_wake), color = Color.White.copy(alpha = 0.4f), fontSize = 15.sp) }
}

fun copyToClipboard(context: Context, text: String) {
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("SnapEye", text))
}
