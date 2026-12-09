package com.blainemiller.snapeye.ui

import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.blainemiller.snapeye.R

/** Whether the first-run welcome has been shown. */
object Onboarding {
    private const val PREFS = "onboarding"
    private const val SEEN = "seen"
    fun seen(context: Context): Boolean = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean(SEEN, false)
    fun markSeen(context: Context) { context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putBoolean(SEEN, true).apply() }
}

/** What the app is, in plain words: each tab in a sentence, and that nothing leaves the phone except to a computer you pair. */
@Composable
fun HowItWorks(modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        for (line in listOf(R.string.welcome_camera, R.string.welcome_remote, R.string.welcome_capture, R.string.welcome_private)) {
            Text(stringResource(line), color = MaterialTheme.colorScheme.onSurface)
        }
    }
}

@Composable
fun Welcome(onDone: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDone,
        title = { Text(stringResource(R.string.welcome_title)) },
        text = { HowItWorks(Modifier.testTag("welcome-text")) },
        confirmButton = { TextButton(onDone, Modifier.testTag("welcome-ok")) { Text(stringResource(R.string.welcome_ok)) } },
    )
}
