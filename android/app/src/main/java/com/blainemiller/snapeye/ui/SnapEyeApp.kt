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
import androidx.compose.runtime.Composable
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
    SnapEyeTheme {
        var tab by rememberSaveable { mutableStateOf(start) }
        val wantRecord by CaptureRequests.record.collectAsState()
        LaunchedEffect(wantRecord) { if (wantRecord) tab = Tab.Capture }
        Scaffold(bottomBar = {
            NavigationBar {
                for (t in Tab.entries) NavigationBarItem(
                    selected = tab == t, onClick = { tab = t },
                    icon = { Icon(t.icon, null) }, label = { Text(stringResource(t.label)) },
                    modifier = Modifier.testTag("tab-${t.name.lowercase()}"),
                )
            }
        }) { pad ->
            Box(Modifier.padding(pad)) {
                when (tab) {
                    Tab.Camera -> CameraScreen(scan = { r, c -> QrScanner(r, c) })
                    Tab.Remote -> RemoteScreen(remote, scan = { r, c -> QrScanner(r, c) })
                    Tab.Capture -> CaptureScreen()
                    Tab.About -> AboutScreen()
                }
            }
        }
    }
}
