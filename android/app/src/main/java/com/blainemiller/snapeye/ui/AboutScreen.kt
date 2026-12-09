package com.blainemiller.snapeye.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import com.blainemiller.snapeye.BuildConfig
import com.blainemiller.snapeye.R

/** The privacy text also appears in the store listing; keep them the same (design/RELEASING-ANDROID.md). */
@Composable
fun AboutScreen() {
    Page(stringResource(R.string.tab_about)) {
        Card {
            Text("SnapEye ${BuildConfig.VERSION_NAME}", style = MaterialTheme.typography.titleMedium)
            Text(stringResource(R.string.about_summary), color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Card {
            Text(stringResource(R.string.how_title), style = MaterialTheme.typography.titleMedium)
            HowItWorks(Modifier.testTag("how-it-works"))
        }
        Card {
            Text(stringResource(R.string.privacy_title), style = MaterialTheme.typography.titleMedium)
            Text(stringResource(R.string.privacy))
        }
        Card {
            Text(stringResource(R.string.permissions_title), style = MaterialTheme.typography.titleMedium)
            Text(stringResource(R.string.permissions))
        }
        SupportSections()
    }
}
