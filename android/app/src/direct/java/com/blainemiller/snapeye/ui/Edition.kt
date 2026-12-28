package com.blainemiller.snapeye.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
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
import com.blainemiller.snapeye.remote.Control
import com.blainemiller.snapeye.remote.PaidFeatureRequired
import com.blainemiller.snapeye.remote.Plan

/*
 * The direct edition (the APK people download from us): the Remote shows the plan of the computer it is paired
 * with. The Google Play edition compiles src/play instead, which has the same functions and names no plan.
 */

/** Always visible while the plan is not running, so the lock on Record is never a surprise. */
@Composable
internal fun PlanMark(plan: Plan?) {
    if (plan?.preview == true) Text(
        stringResource(R.string.plan_free_preview), Modifier.testTag("plan-mark"),
        style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary,
    )
}

/** Drawn locked and still pressable: pressing it opens the paywall. Stopping is never locked. */
@Composable
internal fun recordFace(record: Control, plan: Plan?): ButtonFace =
    if (!record.active && plan?.locks("recording") == true) ButtonFace("\uD83D\uDD12 ${record.label}", "${record.label}, ${stringResource(R.string.lock_needs)}")
    else ButtonFace(record.label)

/** A way to support the work; hidden when Google Play installed the app (see [Distribution]). */
@Composable
internal fun FundingRow(actions: SupportActions) {
    if (actions.showFunding) {
        LinkRow("support-funding", stringResource(R.string.funding_title), stringResource(R.string.funding_sub)) { actions.open(FUNDING_LINK) }
    }
}

internal const val FUNDING_LINK = "https://wemiller.com/support/"

/** The refusal as a paywall: the one sentence, the optional-support line, and a way back to everything else. */
@Composable
internal fun RefusedPress(refusal: PaidFeatureRequired, onDismiss: () -> Unit) {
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
internal fun PlanCard(plan: Plan?) {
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
