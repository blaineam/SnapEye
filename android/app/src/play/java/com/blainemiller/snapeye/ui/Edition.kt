package com.blainemiller.snapeye.ui

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.remote.Control
import com.blainemiller.snapeye.remote.PaidFeatureRequired
import com.blainemiller.snapeye.remote.Plan

/*
 * The Google Play edition (`-PsnapeyeStore=play`): the free app, which names no plan, price or purchase anywhere.
 * The computer still decides what it starts; when it declines a press, this phone says only that. These are the
 * same functions as src/direct, and scripts/release/play_edition.py checks the built bundle.
 */

@Composable
internal fun PlanMark(plan: Plan?) = Unit

@Composable
internal fun PlanCard(plan: Plan?) = Unit

@Composable
internal fun recordFace(record: Control, plan: Plan?): ButtonFace = ButtonFace(record.label)

@Composable
internal fun FundingRow(actions: SupportActions) = Unit

/** The computer did not start what was pressed: one plain line, and the way back. */
@Composable
internal fun RefusedPress(refusal: PaidFeatureRequired, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss, modifier = Modifier.testTag("not-started"),
        text = { Text(stringResource(R.string.remote_not_started), Modifier.testTag("not-started-text")) },
        confirmButton = { TextButton(onDismiss, Modifier.testTag("not-started-ok")) { Text(stringResource(R.string.welcome_ok)) } },
    )
}
