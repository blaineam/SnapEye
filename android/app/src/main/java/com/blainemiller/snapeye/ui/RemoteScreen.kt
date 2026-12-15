package com.blainemiller.snapeye.ui

import com.blainemiller.snapeye.remote.Pictures
import com.blainemiller.snapeye.remote.Control
import com.blainemiller.snapeye.capture.clockText
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.draw.clip
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.background
import androidx.compose.foundation.Image
import android.graphics.BitmapFactory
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
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.TextButton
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
import com.blainemiller.snapeye.remote.PaidFeatureRequired
import com.blainemiller.snapeye.remote.Plan
import com.blainemiller.snapeye.remote.Press
import com.blainemiller.snapeye.remote.RemoteModel
import com.blainemiller.snapeye.remote.RemoteState
import com.blainemiller.snapeye.remote.RemoteUi
import kotlinx.coroutines.launch

/** The width of a scene in the strip. */
private val CHIP = 112.dp

/** From this width the control surface has two columns (a 7-inch tablet held upright is just over it). */
private val TWO_COLUMNS = 580.dp

/** Studio buttons behind "More", in this order; the editing ones (undo, media, matching…) are not offered. */
private val MORE = listOf("standby", "pause", "auto")

/** Buttons that have their own place on the screen. */
private val PLACED = listOf("preview:", "title:", "mute:", "mutebus:", "solo:")

/** Pair with the SnapEye on a computer, then run its Studio from the phone: scenes, the mixer, titles. */
@Composable
fun RemoteScreen(model: RemoteModel, scan: @Composable (onResult: (String) -> Unit, onClose: () -> Unit) -> Unit = { _, _ -> }) {
    val ui by model.ui.collectAsState()
    val scope = rememberCoroutineScope()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    // Reads the computer only while this screen is showing and the app is in front.
    LaunchedEffect(model, ui is RemoteUi.Connected) {
        if (ui is RemoteUi.Connected) lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { launch { model.runPictures() }; model.run() }
    }
    val pictures by model.pictures.collectAsState()
    var scanning by remember { mutableStateOf(false) }
    if (scanning) scan({ text -> scanning = false; scope.launch { model.pairWith(text) } }, { scanning = false })

    Page(stringResource(R.string.tab_remote), maxWidth = 1100.dp) {
        when (val u = ui) {
            is RemoteUi.Unpaired -> Unpaired(
                u, onScan = { scanning = true }, onPair = { scope.launch { model.pairWith(it) } }, onSample = model::startSample,
            )
            is RemoteUi.Pairing -> Pairing(u, onCancel = model::cancelPairing)
            is RemoteUi.Connected -> Connected(
                u, pictures,
                onPress = { scope.launch { model.press(it) } },
                onStudio = { id, arg -> scope.launch { model.studioPress(id, arg) } },
                onOption = { id, v -> scope.launch { model.setOption(id, v) } },
                onComputer = { scope.launch { model.pressComputer(it) } },
                onForget = { scope.launch { model.forget() } },
                onAddress = model::useAddress,
                onDismissPaywall = model::dismissPaywall,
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
private fun Pairing(u: RemoteUi.Pairing, onCancel: () -> Unit) {
    Card {
        Text(stringResource(R.string.pairing_title), style = MaterialTheme.typography.titleMedium)
        val number = u.number
        if (number == null) Text(stringResource(R.string.pairing_reaching), color = MaterialTheme.colorScheme.onSurfaceVariant)
        else {
            Text(number, Modifier.testTag("pair-number"), style = MaterialTheme.typography.displayMedium)
            Text(stringResource(R.string.pairing_number, number))
        }
        OutlinedButton(onCancel, Modifier.testTag("pair-cancel")) { Text(stringResource(R.string.cancel)) }
    }
}

/** The computer did not answer at any address it gave: its address may have changed. */
@Composable
private fun NewAddress(onAddress: (String) -> Unit) {
    var address by rememberSaveable { mutableStateOf("") }
    Text(stringResource(R.string.remote_address_hint), color = MaterialTheme.colorScheme.onSurfaceVariant)
    OutlinedTextField(
        address, { address = it }, Modifier.fillMaxWidth().testTag("address-field"),
        label = { Text(stringResource(R.string.remote_address_label)) }, singleLine = true,
    )
    OutlinedButton({ onAddress(address) }, Modifier.testTag("address-use"), enabled = address.isNotBlank()) { Text(stringResource(R.string.remote_address_use)) }
}

@Composable
private fun Connected(
    u: RemoteUi.Connected,
    pictures: Pictures,
    onPress: (String) -> Unit,
    onStudio: (String, org.json.JSONObject?) -> Unit,
    onOption: (String, Double) -> Unit,
    onComputer: (String) -> Unit,
    onForget: () -> Unit,
    onAddress: (String) -> Unit,
    onDismissPaywall: () -> Unit,
) {
    val s = u.state
    if (u.sample) Surface(
        Modifier.fillMaxWidth().testTag("sample-banner"), shape = RoundedCornerShape(14.dp), color = MaterialTheme.colorScheme.secondary,
    ) { Text(stringResource(R.string.sample_banner), Modifier.padding(14.dp), color = MaterialTheme.colorScheme.onSecondary) }
    u.paywall?.let { Paywall(it, onDismissPaywall) }
    Card {
        Text(s?.title ?: stringResource(R.string.app_name), style = MaterialTheme.typography.titleMedium)
        // Always visible while the plan is not running, so the lock on Record is never a surprise.
        if (s?.plan?.preview == true) Text(
            stringResource(R.string.plan_free_preview), Modifier.testTag("plan-mark"),
            style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary,
        )
        Text(
            s?.status ?: stringResource(R.string.remote_connecting, u.host),
            color = if (s?.live == true) Snap.Rec else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.testTag("status"),
        )
        u.error?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("error")) }
        if (u.unreachable) NewAddress(onAddress)
    }
    if (s == null) { ForgetButton(onForget); return }

    // A tablet, or a phone on its side, shows switching on the left and sound and titles on the right.
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        if (maxWidth >= TWO_COLUMNS) Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Column(Modifier.weight(1f).testTag("column-switching"), verticalArrangement = Arrangement.spacedBy(16.dp)) { Switching(u, s, pictures, onPress, onComputer) }
            Column(Modifier.weight(1f).testTag("column-sound"), verticalArrangement = Arrangement.spacedBy(16.dp)) { SoundAndTitles(u, s, onPress, onStudio, onOption) }
        } else Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Switching(u, s, pictures, onPress, if (s.isStudio) onComputer else null)
            SoundAndTitles(u, s, onPress, onStudio, onOption)
            if (!s.isStudio) Computer(s, onComputer)
        }
    }
    ForgetButton(onForget)
}

/** Scenes, program and preview, and the live buttons; on a wide screen the computer's own buttons too. */
@Composable
private fun Switching(u: RemoteUi.Connected, s: RemoteState, pictures: Pictures, onPress: (String) -> Unit, onComputer: ((String) -> Unit)?) {
    val scenes = s.scenes
    val shown = setOf("take") + scenes.map { s.previewControl(it.id) }
    val take = s.controls.firstOrNull { it.id == "take" }
    val program = scenes.firstOrNull { it.program }
    val preview = scenes.firstOrNull { it.preview }
    val studio = s.isStudio
    val cut = if (studio) s.controls.firstOrNull { it.id == "cut" } else null
    if (scenes.isNotEmpty() || take != null) Card {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Monitor(stringResource(R.string.remote_on_air), program?.name ?: "–", pictures.program, Snap.Rec, "program", Modifier.weight(1f))
            Monitor(stringResource(R.string.remote_next), preview?.name ?: "–", pictures.preview, Snap.Ok, "preview", Modifier.weight(1f))
        }
        // The two ways to change what is on air sit together.
        if (take != null || cut != null) Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if (cut != null) OutlinedButton(
                { onPress(cut.id) }, Modifier.weight(1f).heightIn(min = 56.dp).testTag("control-cut"), enabled = u.busy == null && !cut.disabled,
                shape = RoundedCornerShape(14.dp),
            ) { Text(cut.label) }
            if (take != null) Button(
                { onPress(take.id) }, Modifier.weight(2f).heightIn(min = 56.dp).testTag("control-take"),
                enabled = u.busy == null && !take.disabled, shape = RoundedCornerShape(14.dp),
            ) { Text(take.label, style = MaterialTheme.typography.titleMedium) }
        }
        if (scenes.isNotEmpty()) {
            // The strip follows what is on air (only that: following the preview would move it under a finger).
            val strip = rememberScrollState()
            val density = LocalDensity.current
            val onAir = scenes.indexOfFirst { it.program }
            LaunchedEffect(onAir) { if (onAir >= 0) strip.animateScrollTo(with(density) { (CHIP + 10.dp).roundToPx() } * (onAir - 1).coerceAtLeast(0)) }
            Row(Modifier.horizontalScroll(strip), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                for (sc in scenes) SceneChip(sc, pictures.scenes[sc.id], enabled = u.busy == null) { onPress(s.previewControl(sc.id)) }
            }
        }
    }

    if (studio) {
        Rundown(u, s, onPress)
        Recorder(u, s, onPress)
        PlanCard(s.plan)
        More(u, s, onPress, onComputer)
    } else {
        val others = s.controls.filter { c -> c.id !in shown && PLACED.none { c.id.startsWith(it) } && c.id != "title_off" }
        if (others.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            for (c in others) ControlButton(u, c, onPress, Modifier.fillMaxWidth().heightIn(min = 64.dp))
        }
        if (onComputer != null) Computer(s, onComputer)
    }
}

@Composable
private fun ControlButton(u: RemoteUi.Connected, c: Control, onPress: (String) -> Unit, modifier: Modifier, locked: Boolean = false) {
    val needs = stringResource(R.string.lock_needs)
    val colors = if (c.active) ButtonDefaults.buttonColors(containerColor = Snap.Rec, contentColor = Color.White)
    else if (c.primary) ButtonDefaults.buttonColors()
    else ButtonDefaults.filledTonalButtonColors()
    Button(
        { onPress(c.id) }, modifier.testTag("control-${c.id}").semantics { contentDescription = if (locked) "${c.label}, $needs" else c.label },
        enabled = u.busy == null && !c.disabled, colors = colors, shape = RoundedCornerShape(14.dp),
    ) { Text(if (locked) "\uD83D\uDD12 ${c.label}" else c.label, style = MaterialTheme.typography.titleSmall) }
}

/** Where the show is: the cue that is on and the one next, with the buttons that move through them. */
@Composable
private fun Rundown(u: RemoteUi.Connected, s: RemoteState, onPress: (String) -> Unit) {
    val go = s.controls.firstOrNull { it.id == "go" }
    val back = s.controls.firstOrNull { it.id == "back" }
    if (s.cues.isEmpty() || (go == null && back == null)) return
    Card(Modifier.testTag("rundown")) {
        Text(stringResource(R.string.remote_rundown), style = MaterialTheme.typography.titleMedium)
        val now = s.cues.firstOrNull { it.current }?.name
        Text(if (now != null) stringResource(R.string.remote_cue_now, now) else stringResource(R.string.remote_cue_not_started), Modifier.testTag("cue-now"))
        Text(
            stringResource(R.string.remote_cue_next, s.cues.firstOrNull { it.next }?.name ?: "–"), Modifier.testTag("cue-next"),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if (back != null) ControlButton(u, back, onPress, Modifier.weight(1f))
            if (go != null) ControlButton(u, go.copy(primary = true), onPress, Modifier.weight(1f))
        }
    }
}

/** The recording: whether it runs, for how long when the Studio says, and the one button for it. */
@Composable
private fun Recorder(u: RemoteUi.Connected, s: RemoteState, onPress: (String) -> Unit) {
    val record = s.controls.firstOrNull { it.id == "record" } ?: return
    Card {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            val time = s.recording?.elapsedUs?.let { clockText(it / 1000) }
            Text(
                stringResource(if (record.active) R.string.remote_recording else R.string.remote_not_recording) + (time?.let { "  $it" } ?: ""),
                Modifier.weight(1f).testTag("record-state"), style = MaterialTheme.typography.titleMedium,
                color = if (record.active) Snap.Rec else MaterialTheme.colorScheme.onSurfaceVariant,
            )
            // Drawn locked and still pressable: pressing it opens the paywall. Stopping is never locked.
            ControlButton(u, record, onPress, Modifier.heightIn(min = 48.dp), locked = !record.active && s.plan?.locks("recording") == true)
        }
    }
}

/** What is needed now and then: standby, pause, the auto-director, and the computer's own buttons. */
@Composable
private fun More(u: RemoteUi.Connected, s: RemoteState, onPress: (String) -> Unit, onComputer: ((String) -> Unit)?) {
    val rest = MORE.mapNotNull { id -> s.controls.firstOrNull { it.id == id } }
    if (rest.isEmpty() && s.computer.isEmpty()) return
    var open by rememberSaveable { mutableStateOf(false) }
    // Something in here that is on (a pause, the auto-director) must not be out of sight.
    val shown = open || rest.any { it.active }
    OutlinedButton({ open = !shown }, Modifier.testTag("more"), shape = RoundedCornerShape(14.dp)) {
        Text(stringResource(if (shown) R.string.remote_less else R.string.remote_more))
    }
    if (shown) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (c in rest) ControlButton(u, c, onPress, Modifier.fillMaxWidth())
        }
        if (onComputer != null) Computer(s, onComputer)
    }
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

/** A picture from a data file the Studio sent; null (and a plain dark frame) when it is not one. */
@Composable
private fun picture(bytes: ByteArray?): ImageBitmap? =
    remember(bytes) { bytes?.let { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() } }

/** A small monitor: the picture, framed in its tally colour, with what it is and which scene. */
@Composable
private fun Monitor(label: String, name: String, bytes: ByteArray?, tint: Color, which: String, modifier: Modifier) {
    Column(modifier.testTag("$which-name"), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Box(
            Modifier.fillMaxWidth().aspectRatio(16f / 9f).clip(RoundedCornerShape(10.dp)).background(Color.Black).border(2.dp, tint, RoundedCornerShape(10.dp)),
        ) {
            picture(bytes)?.let { Image(it, null, Modifier.fillMaxSize().testTag("$which-picture"), contentScale = ContentScale.Crop) }
        }
        Text(label, style = MaterialTheme.typography.labelMedium, color = tint)
        Text(name, style = MaterialTheme.typography.titleSmall, maxLines = 1)
    }
}

@Composable
private fun SceneChip(scene: Item, bytes: ByteArray?, enabled: Boolean, onClick: () -> Unit) {
    val tint = if (scene.program) Snap.Rec else if (scene.preview) Snap.Ok else MaterialTheme.colorScheme.outline
    val state = stringResource(if (scene.program) R.string.remote_on_air else if (scene.preview) R.string.remote_next else R.string.remote_off)
    Surface(
        onClick, Modifier.width(CHIP).testTag("scene-${scene.id}").semantics { stateDescription = state },
        enabled = enabled, shape = RoundedCornerShape(10.dp), color = MaterialTheme.colorScheme.surfaceVariant,
        border = androidx.compose.foundation.BorderStroke(if (scene.program || scene.preview) 3.dp else 1.dp, tint),
    ) {
        Column {
            Box(Modifier.fillMaxWidth().aspectRatio(16f / 9f).background(Color.Black)) {
                picture(bytes)?.let { Image(it, null, Modifier.fillMaxSize().testTag("thumb-${scene.id}"), contentScale = ContentScale.Crop) }
            }
            Text(scene.name, Modifier.padding(horizontal = 8.dp, vertical = 6.dp), style = MaterialTheme.typography.labelMedium, minLines = 2, maxLines = 2)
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

/** The refusal as a paywall: the one sentence, the optional-support line, and a way back to everything else. */
@Composable
private fun Paywall(refusal: PaidFeatureRequired, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss, modifier = Modifier.testTag("paywall"),
        title = { Text(stringResource(R.string.paywall_title)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(stringResource(R.string.paywall_reason), Modifier.testTag("paywall-reason"))
                Text(stringResource(R.string.plan_held), Modifier.testTag("paywall-held"), color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(stringResource(R.string.paywall_optional), Modifier.testTag("paywall-support"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        confirmButton = { TextButton(onDismiss, Modifier.testTag("paywall-keep")) { Text(stringResource(R.string.paywall_keep)) } },
    )
}

/** The computer's plan: its name, where it comes from, when it ends. Shown only while the computer enforces one. */
@Composable
private fun PlanCard(plan: Plan?) {
    if (plan == null || !plan.enforced) return
    Card(Modifier.testTag("plan-card")) {
        Text(stringResource(R.string.plan_title), style = MaterialTheme.typography.titleMedium)
        Text(planName(plan.plan), Modifier.testTag("plan-name"), style = MaterialTheme.typography.titleSmall)
        if (plan.paid) {
            Text(stringResource(R.string.plan_source, planSource(plan.source)), Modifier.testTag("plan-source"), color = MaterialTheme.colorScheme.onSurfaceVariant)
            val ends = plan.expiresAt?.let { java.text.DateFormat.getDateInstance().format(java.util.Date(it * 1000)) } ?: stringResource(R.string.plan_never)
            Text(stringResource(R.string.plan_ends, ends), Modifier.testTag("plan-ends"), color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Text(stringResource(R.string.plan_held), color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
        Text(stringResource(R.string.plan_nothing_removed), color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
        Text(stringResource(R.string.paywall_optional), Modifier.testTag("plan-support"), color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
private fun planName(plan: String): String = stringResource(
    when (plan) {
        "trial" -> R.string.plan_name_trial
        "active" -> R.string.plan_name_active
        "grace" -> R.string.plan_name_grace
        "expired" -> R.string.plan_name_expired
        else -> R.string.plan_name_free
    },
)

@Composable
private fun planSource(source: String?): String = when (source) {
    "licence" -> stringResource(R.string.plan_src_licence)
    "play" -> stringResource(R.string.plan_src_play)
    "storekit" -> stringResource(R.string.plan_src_storekit)
    "suite" -> stringResource(R.string.plan_src_suite)
    else -> source.orEmpty()
}
