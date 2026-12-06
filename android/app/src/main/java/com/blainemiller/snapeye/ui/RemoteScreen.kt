package com.blainemiller.snapeye.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.remote.GalleryEntry
import com.blainemiller.snapeye.remote.Item
import com.blainemiller.snapeye.remote.Press
import com.blainemiller.snapeye.remote.RemoteModel
import com.blainemiller.snapeye.remote.RemoteState
import com.blainemiller.snapeye.remote.RemoteUi
import kotlinx.coroutines.launch

/** The width of a scene in the strip. */
private val CHIP = 112.dp

/** From this width the control surface has two columns (a 7-inch tablet held upright is just over it). */
private val TWO_COLUMNS = 580.dp

/** The Studio buttons a phone offers beside scenes, mixer and titles, in this order. */
private val LIVE = listOf("cut", "go", "back", "record", "standby", "pause", "auto")

/** Pair with the SnapEye on a computer, then run its Studio from the phone: scenes, the mixer, titles. */
@Composable
fun RemoteScreen(model: RemoteModel, scan: @Composable (onResult: (String) -> Unit, onClose: () -> Unit) -> Unit = { _, _ -> }) {
    val ui by model.ui.collectAsState()
    val scope = rememberCoroutineScope()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    // Reads the computer only while this screen is showing and the app is in front.
    LaunchedEffect(model, ui is RemoteUi.Connected) {
        if (ui is RemoteUi.Connected) lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { model.run() }
    }
    var scanning by remember { mutableStateOf(false) }
    if (scanning) scan({ text -> scanning = false; scope.launch { model.pairWith(text) } }, { scanning = false })

    Page(stringResource(R.string.tab_remote), maxWidth = 1100.dp) {
        when (val u = ui) {
            is RemoteUi.Unpaired -> Unpaired(
                u, onScan = { scanning = true }, onPair = { scope.launch { model.pairWith(it) } }, onSample = model::startSample,
            )
            is RemoteUi.Connected -> Connected(
                u,
                onPress = { scope.launch { model.press(it) } },
                onStudio = { id, arg -> scope.launch { model.studioPress(id, arg) } },
                onOption = { id, v -> scope.launch { model.setOption(id, v) } },
                onComputer = { scope.launch { model.pressComputer(it) } },
                onForget = model::forget,
            )
        }
    }
}

@Composable
private fun Unpaired(u: RemoteUi.Unpaired, onScan: () -> Unit, onPair: (String) -> Unit, onSample: () -> Unit) {
    var link by remember { mutableStateOf("") }
    Card {
        Text(stringResource(R.string.remote_intro_title), style = MaterialTheme.typography.titleMedium)
        Text(stringResource(R.string.remote_intro), color = MaterialTheme.colorScheme.onSurfaceVariant)
        Button(onScan, Modifier.fillMaxWidth().testTag("scan")) { Text(stringResource(R.string.remote_scan)) }
        OutlinedTextField(
            link, { link = it }, Modifier.fillMaxWidth().testTag("paste-field"),
            label = { Text(stringResource(R.string.remote_paste)) }, singleLine = true,
        )
        OutlinedButton({ onPair(link) }, Modifier.fillMaxWidth().testTag("pair-button"), enabled = link.isNotBlank()) { Text(stringResource(R.string.remote_pair)) }
        u.error?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("error")) }
    }
    Card {
        Text(stringResource(R.string.sample_card_title), style = MaterialTheme.typography.titleMedium)
        Text(stringResource(R.string.sample_card_text), color = MaterialTheme.colorScheme.onSurfaceVariant)
        OutlinedButton(onSample, Modifier.fillMaxWidth().testTag("try-sample")) { Text(stringResource(R.string.sample_try)) }
    }
}

@Composable
private fun Connected(
    u: RemoteUi.Connected,
    onPress: (String) -> Unit,
    onStudio: (String, org.json.JSONObject?) -> Unit,
    onOption: (String, Double) -> Unit,
    onComputer: (String) -> Unit,
    onForget: () -> Unit,
) {
    val s = u.state
    if (u.sample) Surface(
        Modifier.fillMaxWidth().testTag("sample-banner"), shape = RoundedCornerShape(14.dp), color = MaterialTheme.colorScheme.secondary,
    ) { Text(stringResource(R.string.sample_banner), Modifier.padding(14.dp), color = MaterialTheme.colorScheme.onSecondary) }
    Card {
        Text(s?.title ?: stringResource(R.string.app_name), style = MaterialTheme.typography.titleMedium)
        Text(
            s?.status ?: stringResource(R.string.remote_connecting, u.host),
            color = if (s?.live == true) Snap.Rec else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.testTag("status"),
        )
        u.error?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("error")) }
    }
    if (s == null) { ForgetButton(onForget); return }

    // A tablet, or a phone on its side, shows switching on the left and sound and titles on the right.
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        if (maxWidth >= TWO_COLUMNS) Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Column(Modifier.weight(1f).testTag("column-switching"), verticalArrangement = Arrangement.spacedBy(16.dp)) { Switching(u, s, onPress, onComputer) }
            Column(Modifier.weight(1f).testTag("column-sound"), verticalArrangement = Arrangement.spacedBy(16.dp)) { SoundAndTitles(u, s, onPress, onStudio, onOption) }
        } else Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Switching(u, s, onPress, null)
            SoundAndTitles(u, s, onPress, onStudio, onOption)
            Computer(s, onComputer)
        }
    }
    ForgetButton(onForget)
}

/** Scenes, program and preview, and the live buttons; on a wide screen the computer's own buttons too. */
@Composable
private fun Switching(u: RemoteUi.Connected, s: RemoteState, onPress: (String) -> Unit, onComputer: ((String) -> Unit)?) {
    val scenes = s.scenes
    val shown = setOf("take") + scenes.map { s.previewControl(it.id) }
    val take = s.controls.firstOrNull { it.id == "take" }
    val program = scenes.firstOrNull { it.program }
    val preview = scenes.firstOrNull { it.preview }
    if (scenes.isNotEmpty() || take != null) Card {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Monitor(stringResource(R.string.remote_on_air), program?.name ?: "–", Snap.Rec, Modifier.weight(1f).testTag("program-name"))
            Monitor(stringResource(R.string.remote_next), preview?.name ?: "–", Snap.Ok, Modifier.weight(1f).testTag("preview-name"))
        }
        if (take != null) Button(
            { onPress(take.id) }, Modifier.fillMaxWidth().heightIn(min = 60.dp).testTag("control-take"),
            enabled = u.busy == null && !take.disabled,
        ) { Text(take.label, style = MaterialTheme.typography.titleMedium) }
        if (scenes.isNotEmpty()) {
            Text(stringResource(R.string.remote_scenes), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
            // The strip follows what is on air (only that: following the preview would move it under a finger).
            val strip = rememberScrollState()
            val density = LocalDensity.current
            val onAir = scenes.indexOfFirst { it.program }
            LaunchedEffect(onAir) { if (onAir >= 0) strip.animateScrollTo(with(density) { (CHIP + 10.dp).roundToPx() } * (onAir - 1).coerceAtLeast(0)) }
            Row(Modifier.horizontalScroll(strip), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                for (sc in scenes) SceneChip(sc, enabled = u.busy == null) { onPress(s.previewControl(sc.id)) }
            }
        }
    }

    // Scenes, titles and the mixer have their own places; a Studio also lists them as plain buttons.
    val placed = listOf("preview:", "title:", "mute:", "mutebus:", "solo:")
    val loose = s.controls.filter { c -> c.id !in shown && placed.none { c.id.startsWith(it) } && c.id != "title_off" }
    // A Studio lists every editing action too (undo, media, matching…); on a phone only the live ones help.
    val studio = s.items.any { it.kind == "scene" }
    val others = if (studio) LIVE.mapNotNull { id -> loose.firstOrNull { it.id == id } } else loose
    // A Studio's live buttons sit two to a row; a plain computer's few buttons stay large.
    if (others.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(if (studio) 8.dp else 12.dp)) {
        for (pair in others.chunked(if (studio) 2 else 1)) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
          for (c in pair) {
            val colors = if (c.active) ButtonDefaults.buttonColors(containerColor = Snap.Rec, contentColor = Color.White)
            else if (c.primary) ButtonDefaults.buttonColors()
            else ButtonDefaults.filledTonalButtonColors()
            Button(
                { onPress(c.id) },
                Modifier.weight(1f).heightIn(min = if (studio) 48.dp else 64.dp).testTag("control-${c.id}").semantics { contentDescription = c.label },
                enabled = u.busy == null && !c.disabled, colors = colors,
            ) { Text(c.label, style = MaterialTheme.typography.titleMedium) }
          }
        }
    }

    if (onComputer != null) Computer(s, onComputer)
}

@Composable
private fun SoundAndTitles(
    u: RemoteUi.Connected, s: RemoteState, onPress: (String) -> Unit,
    onStudio: (String, org.json.JSONObject?) -> Unit, onOption: (String, Double) -> Unit,
) {
    val strips = s.channels + s.buses
    if (strips.isNotEmpty()) Card(Modifier.testTag("mixer")) {
        Text(stringResource(R.string.remote_mixer), style = MaterialTheme.typography.titleMedium)
        for (c in strips) MixerStrip(s, c, onStudio, onOption)
    }

    val titles = s.titleEntries
    val titlesOff = s.controls.firstOrNull { it.id == "title_off" }
    if (titles.isNotEmpty()) Card(Modifier.testTag("titles")) {
        Text(stringResource(R.string.remote_titles), style = MaterialTheme.typography.titleMedium)
        for (t in titles) TitleRow(t, enabled = u.busy == null) { press ->
            if (press.arg == null && s.controls.any { it.id == press.id }) onPress(press.id) else onStudio(press.id, press.arg)
        }
        if (titlesOff != null) OutlinedButton({ onPress(titlesOff.id) }, Modifier.fillMaxWidth().testTag("title-off")) { Text(stringResource(R.string.remote_hide_titles)) }
    }
}

@Composable
private fun Computer(s: RemoteState, onComputer: (String) -> Unit) {
    if (s.computer.isNotEmpty()) Card {
        Text(stringResource(R.string.remote_computer), style = MaterialTheme.typography.titleMedium)
        for (c in s.computer) OutlinedButton(
            { onComputer(c.id) }, Modifier.fillMaxWidth().testTag("computer-${c.id}"), enabled = !c.disabled,
        ) { Text(c.label) }
    }
}

@Composable
private fun ForgetButton(onForget: () -> Unit) {
    OutlinedButton(onForget, Modifier.testTag("forget")) { Text(stringResource(R.string.remote_forget)) }
}

@Composable
private fun Monitor(label: String, name: String, tint: Color, modifier: Modifier) {
    Column(modifier.border(2.dp, tint, RoundedCornerShape(14.dp)).padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = tint)
        Text(name, style = MaterialTheme.typography.titleMedium, maxLines = 1)
    }
}

@Composable
private fun SceneChip(scene: Item, enabled: Boolean, onClick: () -> Unit) {
    val tint = if (scene.program) Snap.Rec else if (scene.preview) Snap.Ok else MaterialTheme.colorScheme.outline
    val state = stringResource(if (scene.program) R.string.remote_on_air else if (scene.preview) R.string.remote_next else R.string.remote_off)
    Surface(
        onClick, Modifier.width(CHIP).heightIn(min = 56.dp).testTag("scene-${scene.id}").semantics { stateDescription = state },
        enabled = enabled, shape = RoundedCornerShape(14.dp), color = MaterialTheme.colorScheme.surfaceVariant,
        border = androidx.compose.foundation.BorderStroke(if (scene.program || scene.preview) 3.dp else 1.dp, tint),
    ) {
        Box(Modifier.padding(10.dp), contentAlignment = Alignment.Center) {
            Text(scene.name, style = MaterialTheme.typography.labelLarge, maxLines = 2)
        }
    }
}

@Composable
private fun MixerStrip(s: RemoteState, c: Item, onStudio: (String, org.json.JSONObject?) -> Unit, onOption: (String, Double) -> Unit) {
    val fader = s.faderFor(c)
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(c.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge, maxLines = 1)
            val muteState = stringResource(if (c.mute) R.string.remote_state_muted else R.string.remote_state_live)
            val muteId = if (c.kind == "bus") "mutebus:${c.id}" else "mute:${c.id}"
            val colors = if (c.mute) ButtonDefaults.buttonColors(containerColor = Snap.Rec, contentColor = Color.White) else ButtonDefaults.filledTonalButtonColors()
            Button({ onStudio(muteId, null) }, Modifier.testTag("mute-${c.id}").semantics { stateDescription = muteState }, colors = colors) {
                Text(stringResource(R.string.remote_mute))
            }
        }
        Meter(c, Modifier.fillMaxWidth().height(10.dp).testTag("meter-${c.id}"))
        if (fader != null) {
            var drag by remember(fader.id) { mutableStateOf<Float?>(null) }
            val shown = drag ?: (fader.value ?: 0.0).toFloat()
            Row(verticalAlignment = Alignment.CenterVertically) {
                Slider(
                    shown, { drag = it },
                    Modifier.weight(1f).testTag("fader-${c.id}"),
                    valueRange = (fader.min ?: -60.0).toFloat()..(fader.max ?: 12.0).toFloat(),
                    onValueChangeFinished = { drag?.let { v -> onOption(fader.id, v.toDouble()) }; drag = null },
                )
                Text(stringResource(R.string.remote_db, shown), Modifier.width(72.dp).testTag("db-${c.id}"), style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}

/** A level bar from -60 to 0 dB with a thin mark where the recent peak was; it eases between readings. */
@Composable
private fun Meter(c: Item, modifier: Modifier) {
    fun frac(db: Double?) = if (db == null) 0f else ((db + 60.0) / 60.0).toFloat().coerceIn(0f, 1f)
    val level by animateFloatAsState(frac(c.peakDb), tween(140), label = "level")
    val hold by animateFloatAsState(frac(c.holdDb), tween(260), label = "hold")
    val track = MaterialTheme.colorScheme.surfaceVariant
    val tick = MaterialTheme.colorScheme.onSurface
    val db = c.peakDb?.let { "%.0f dB".format(java.util.Locale.ROOT, it) } ?: "–"
    Canvas(modifier.semantics { stateDescription = db }) {
        drawRoundRect(track, size = size, cornerRadius = androidx.compose.ui.geometry.CornerRadius(size.height / 2))
        val w = size.width * level
        drawRoundRect(
            if (level > 0.9f) Snap.Rec else Snap.Ok, size = Size(w, size.height),
            cornerRadius = androidx.compose.ui.geometry.CornerRadius(size.height / 2),
        )
        if (hold > 0f) drawLine(tick, Offset(size.width * hold, 0f), Offset(size.width * hold, size.height), strokeWidth = 3f)
    }
}

@Composable
private fun TitleRow(t: GalleryEntry, enabled: Boolean, onPress: (Press) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(t.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge, maxLines = 2)
        // A title that is on screen offers to come off when the Studio says how; otherwise it can be put up.
        val hide = if (t.on) t.hide else null
        if (hide != null) OutlinedButton({ onPress(hide) }, Modifier.testTag("title-hide-${t.id}"), enabled = enabled) { Text(stringResource(R.string.remote_hide)) }
        else if (t.show != null) Button({ onPress(t.show) }, Modifier.testTag("title-${t.id}"), enabled = enabled) { Text(stringResource(R.string.remote_show)) }
    }
}
