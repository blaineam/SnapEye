package com.blainemiller.snapeye.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.blainemiller.snapeye.R

/** Where each row goes. Kept in one place so a test can check them. */
object SupportLinks {
    const val FUNDING = "https://wemiller.com/support/"
    const val FAQ = "https://wemiller.com/tools/snapeye/faq/"
    const val ISSUES = "https://github.com/blaineam/SnapEye/issues/new"
    const val APPS = "https://wemiller.com/apps/"
    const val PLAY = "https://play.google.com/store/apps/details?id=com.blainemiller.snapeye"
    const val SITE = "https://wemiller.com/tools/snapeye/"
}

/**
 * The same sections as MillerKit's SupportSection and LoveThisAppSection on Apple platforms, with the same wording
 * and the same translations. The funding row is hidden when Google Play installed the app, which mirrors how
 * MillerKit hides it in anything Apple distributes: Play's payments policy is strict about links that take money
 * outside Play, so the store build stays clear of it and direct downloads (GitHub, F-Droid-style APKs) show it.
 */
object Distribution {
    private const val PLAY_STORE = "com.android.vending"
    fun allowsFundingLink(installer: String?) = installer != PLAY_STORE

    fun installer(context: Context): String? = try {
        context.packageManager.getInstallSourceInfo(context.packageName).installingPackageName
    } catch (_: Exception) { null }
}

class SupportActions(
    val open: (String) -> Unit,
    val share: () -> Unit,
    val showFunding: Boolean,
)

@Composable
fun rememberSupportActions(): SupportActions {
    val context = LocalContext.current
    return SupportActions(
        open = { url -> openLink(context, url) },
        share = { share(context) },
        showFunding = Distribution.allowsFundingLink(Distribution.installer(context)),
    )
}

private fun openLink(context: Context, url: String) {
    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
}

private fun share(context: Context) {
    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "SnapEye ${SupportLinks.SITE}")
    runCatching { context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
}

@Composable
private fun LinkRow(tag: String, title: String, subtitle: String? = null, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(role = Role.Button, onClick = onClick).testTag(tag).padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            if (subtitle != null) Text(subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Text("↗", color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
fun SupportSections(actions: SupportActions = rememberSupportActions()) {
    val app = stringResource(R.string.app_name)
    Card {
        Text(stringResource(R.string.support_header), style = MaterialTheme.typography.titleMedium)
        LinkRow("support-issue", stringResource(R.string.support_issue)) { actions.open(SupportLinks.ISSUES) }
        LinkRow("support-feature", stringResource(R.string.support_feature)) { actions.open(SupportLinks.ISSUES) }
        LinkRow("support-question", stringResource(R.string.support_question)) { actions.open(SupportLinks.FAQ) }
        Text(stringResource(R.string.support_footer), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    Card {
        Text(stringResource(R.string.love_header, app), style = MaterialTheme.typography.titleMedium)
        LinkRow("love-rate", stringResource(R.string.love_rate, app), stringResource(R.string.love_rate_sub)) { actions.open(SupportLinks.PLAY) }
        LinkRow("love-share", stringResource(R.string.love_share, app)) { actions.share() }
        if (actions.showFunding) {
            LinkRow("support-funding", stringResource(R.string.funding_title), stringResource(R.string.funding_sub)) { actions.open(SupportLinks.FUNDING) }
        }
        LinkRow("love-apps", stringResource(R.string.apps_title), stringResource(R.string.apps_sub)) { actions.open(SupportLinks.APPS) }
        Text(stringResource(R.string.love_footer, app), Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
