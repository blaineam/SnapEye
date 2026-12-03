package com.blainemiller.snapeye.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.blainemiller.snapeye.remote.RemoteModel
import com.blainemiller.snapeye.remote.RemoteUi
import kotlinx.coroutines.launch

/** Pair with the SnapEye on a computer, then press its buttons (the same interface as its browser remote). */
@Composable
fun RemoteScreen(model: RemoteModel, scan: @Composable (onResult: (String) -> Unit, onClose: () -> Unit) -> Unit = { _, _ -> }) {
    val ui by model.ui.collectAsState()
    val scope = rememberCoroutineScope()
    LaunchedEffect(model, ui is RemoteUi.Connected) { if (ui is RemoteUi.Connected) model.run() }
    var scanning by remember { mutableStateOf(false) }
    if (scanning) scan({ text -> scanning = false; scope.launch { model.pairWith(text) } }, { scanning = false })

    Page("Remote") {
        when (val u = ui) {
            is RemoteUi.Unpaired -> Unpaired(u, onScan = { scanning = true }, onPair = { scope.launch { model.pairWith(it) } })
            is RemoteUi.Connected -> Connected(u, onPress = { scope.launch { model.press(it) } }, onForget = model::forget)
        }
    }
}

@Composable
private fun Unpaired(u: RemoteUi.Unpaired, onScan: () -> Unit, onPair: (String) -> Unit) {
    var link by remember { mutableStateOf("") }
    Card {
        Text("Control SnapEye on your computer", style = MaterialTheme.typography.titleMedium)
        Text(
            "In SnapEye on the computer, open Settings and show the phone remote. Scan its code here, " +
                "or paste the link under it. The phone and the computer need to be on the same network.",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Button(onScan, Modifier.fillMaxWidth().testTag("scan")) { Text("Scan the code") }
        OutlinedTextField(
            link, { link = it }, Modifier.fillMaxWidth().testTag("paste-field"),
            label = { Text("Or paste the link") }, singleLine = true,
        )
        OutlinedButton({ onPair(link) }, Modifier.fillMaxWidth().testTag("pair-button"), enabled = link.isNotBlank()) { Text("Pair") }
        u.error?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("error")) }
    }
}

@Composable
private fun Connected(u: RemoteUi.Connected, onPress: (String) -> Unit, onForget: () -> Unit) {
    val s = u.state
    Card {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(s?.title ?: "SnapEye", style = MaterialTheme.typography.titleMedium)
        }
        Text(
            s?.status ?: "Connecting to ${u.host}…",
            color = if (s?.live == true) Snap.Rec else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.testTag("status"),
        )
        u.error?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("error")) }
    }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        for (c in s?.controls.orEmpty()) {
            val colors = if (c.active) ButtonDefaults.buttonColors(containerColor = Snap.Rec, contentColor = androidx.compose.ui.graphics.Color.White)
            else if (c.primary) ButtonDefaults.buttonColors()
            else ButtonDefaults.filledTonalButtonColors()
            Button(
                { onPress(c.id) },
                Modifier.fillMaxWidth().heightIn(min = 64.dp).testTag("control-${c.id}").semantics { contentDescription = c.label },
                enabled = u.busy == null, colors = colors,
            ) { Text(c.label, style = MaterialTheme.typography.titleMedium) }
        }
    }
    OutlinedButton(onForget, Modifier.testTag("forget")) { Text("Forget this computer") }
}
