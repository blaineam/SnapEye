package com.blainemiller.snapeye.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Cast
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.PhotoCamera
import androidx.compose.material.icons.outlined.SettingsRemote
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import android.app.Activity
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import com.blainemiller.snapeye.capture.CaptureRequests
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.remote.RemoteModel

enum class Tab(@androidx.annotation.StringRes val label: Int, val icon: ImageVector) {
    Camera(R.string.tab_camera, Icons.Outlined.PhotoCamera),
    Remote(R.string.tab_remote, Icons.Outlined.SettingsRemote),
    Capture(R.string.tab_capture, Icons.Outlined.Cast),
    About(R.string.tab_about, Icons.Outlined.Info),
}

@Composable
fun SnapEyeApp(remote: RemoteModel, start: Tab = Tab.Camera) {
    var tab by rememberSaveable { mutableStateOf(start) }
    var playing by remember { mutableStateOf(false) }
    val context = androidx.compose.ui.platform.LocalContext.current
    var welcome by rememberSaveable { mutableStateOf(!Onboarding.seen(context)) }
    // As on iPhone: the studio surfaces (the camera, the remote, the player, about) are always dark; the rest follows the system.
    val dark = isSystemInDarkTheme() || tab == Tab.Camera || tab == Tab.Remote || tab == Tab.About || (tab == Tab.Capture && playing)
    val view = LocalView.current
    SideEffect {
        // The status and navigation bar symbols must contrast with what is drawn behind them.
        val window = (view.context as? Activity)?.window ?: return@SideEffect
        WindowCompat.getInsetsController(window, view).apply { isAppearanceLightStatusBars = !dark; isAppearanceLightNavigationBars = !dark }
    }
    SnapEyeTheme(dark) {
        if (welcome) Welcome { Onboarding.markSeen(context); welcome = false }
        val wantRecord by CaptureRequests.record.collectAsState()
        LaunchedEffect(wantRecord) { if (wantRecord) tab = Tab.Capture }
        // The camera is a full-window viewfinder with its own word strip for the four screens
        // (design/CAMERA-SCREEN.md 9.1), so the navigation bar is not drawn there; every other tab keeps it.
        Scaffold(bottomBar = {
            if (tab != Tab.Camera) NavigationBar {
                for (t in Tab.entries) NavigationBarItem(
                    selected = tab == t, onClick = { tab = t },
                    icon = { Icon(t.icon, null) }, label = { Text(stringResource(t.label)) },
                    modifier = Modifier.testTag("tab-${t.name.lowercase()}"),
                )
            }
        }) { pad ->
            Box(if (tab == Tab.Camera) Modifier else Modifier.padding(pad)) {
                when (tab) {
                    Tab.Camera -> CameraScreen(onTab = { tab = it }, scan = { r, c -> QrScanner(r, c) })
                    Tab.Remote -> RemoteScreen(remote, scan = { r, c -> QrScanner(r, c) })
                    Tab.Capture -> CaptureScreen(onPlaying = { playing = it })
                    Tab.About -> AboutScreen()
                }
            }
        }
    }
}
