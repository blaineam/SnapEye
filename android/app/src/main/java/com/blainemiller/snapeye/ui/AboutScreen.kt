package com.blainemiller.snapeye.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import com.blainemiller.snapeye.BuildConfig

/** The privacy text also appears in the store listing; keep them the same (design/RELEASING-ANDROID.md). */
const val PRIVACY = "SnapEye does not upload anything. It has no account, no server of its own, no analytics and no ads. " +
    "Pictures and videos are saved in your gallery on this phone. The phone camera and the remote talk directly to your own computer " +
    "over your own network. SnapEye's code is open source."

@Composable
fun AboutScreen() {
    Page("About") {
        Card {
            Text("SnapEye ${BuildConfig.VERSION_NAME}", style = MaterialTheme.typography.titleMedium)
            Text("Screenshots, screen video, and your phone as a camera, with nothing leaving your devices.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Card {
            Text("Privacy", style = MaterialTheme.typography.titleMedium)
            Text(PRIVACY)
        }
        Card {
            Text("What each permission is for", style = MaterialTheme.typography.titleMedium)
            Text("Camera: the phone camera, and reading the code on your computer.\nMicrophone: the phone camera's sound, and screen video with sound.\nNotifications: showing that the camera or the screen is in use.\nScreen capture: asked by Android each time you start.")
        }
        SupportSections()
    }
}
