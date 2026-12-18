package com.blainemiller.snapeye.ui

import android.media.AudioDeviceInfo
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.audio.AudioInput
import com.blainemiller.snapeye.audio.AudioInputs

@Composable
private fun label(a: AudioInput): String {
    val kind = stringResource(a.kind)
    return if (a.name.isBlank() || a.kind == R.string.input_builtin) kind else "$kind · ${a.name}"
}

/** The microphone to use: "Automatic" (the phone chooses) or one of the microphones connected now. Remembered. */
@Composable
fun InputPicker(modifier: Modifier = Modifier, onChange: (AudioDeviceInfo?) -> Unit = {}) {
    val context = LocalContext.current
    var open by remember { mutableStateOf(false) }
    var inputs by remember { mutableStateOf(AudioInputs.list(context)) }
    var saved by remember { mutableStateOf(AudioInputs.saved(context)) }
    // A microphone that was chosen and is no longer connected shows as Automatic, which is what the phone then does.
    val current = inputs.firstOrNull { it.key == saved } ?: inputs.first()
    Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(stringResource(R.string.input_label), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Box {
            OutlinedButton({ inputs = AudioInputs.list(context); open = true }, Modifier.fillMaxWidth().testTag("input-picker")) { Text(label(current)) }
            DropdownMenu(open, { open = false }) {
                for ((i, a) in inputs.withIndex()) DropdownMenuItem(
                    text = { Text(label(a)) },
                    onClick = { saved = a.key; AudioInputs.save(context, a.key); open = false; onChange(a.device) },
                    modifier = Modifier.testTag("input-$i"),
                )
            }
        }
    }
}

/** A bar that follows the microphone's real level (0 to 1): green, red when it nears full scale. */
@Composable
fun LevelMeter(level: Float, modifier: Modifier = Modifier, tag: String = "level") {
    val v = level.coerceIn(0f, 1f)
    val description = stringResource(R.string.input_level)
    Box(
        modifier.fillMaxWidth().height(10.dp).clip(RoundedCornerShape(5.dp)).background(MaterialTheme.colorScheme.surfaceVariant).testTag(tag)
            .semantics { contentDescription = description; progressBarRangeInfo = ProgressBarRangeInfo(v, 0f..1f) },
    ) {
        Box(Modifier.fillMaxWidth(v).fillMaxHeight().background(if (v > 0.93f) Snap.Rec else Snap.Ok))
    }
}

/**
 * The same choice of microphone as [InputPicker], as a menu that drops from a control (the camera screen's
 * Microphone button). Items are tagged `input-0`, `input-1`… as in the picker.
 */
@Composable
fun InputMenu(open: Boolean, onDismiss: () -> Unit, onChange: (AudioDeviceInfo?) -> Unit = {}) {
    val context = LocalContext.current
    // Listed afresh each time it opens: a headset may have been plugged in since.
    val inputs = remember(open) { AudioInputs.list(context) }
    val saved = remember(open) { AudioInputs.saved(context) }
    DropdownMenu(open, onDismiss) {
        for ((i, a) in inputs.withIndex()) DropdownMenuItem(
            text = { Text((if (a.key == saved) "✓ " else "") + label(a)) },
            onClick = { AudioInputs.save(context, a.key); onDismiss(); onChange(a.device) },
            modifier = Modifier.testTag("input-$i"),
        )
    }
}
