package com.blainemiller.snapeye.capture

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import com.blainemiller.snapeye.MainActivity

/** The Quick Settings tile: start a screen recording, or stop the one running. */
class RecordTileService : TileService() {
    override fun onStartListening() {
        val tile = qsTile ?: return
        tile.state = if (CaptureService.state.value is CaptureState.Recording) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
        tile.updateTile()
    }

    override fun onClick() {
        if (stopOrAsk(this)) return
        // Android's consent dialog needs a screen to come from, so the app opens on Capture.
        val open = Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        if (Build.VERSION.SDK_INT >= 34) startActivityAndCollapse(PendingIntent.getActivity(this, 2, open, PendingIntent.FLAG_IMMUTABLE))
        else collapseOldWay(open)
    }

    @SuppressLint("StartActivityAndCollapseDeprecated")
    @Suppress("DEPRECATION")
    private fun collapseOldWay(open: Intent) = startActivityAndCollapse(open)

    companion object {
        /** Stops a running recording and returns true; otherwise notes that one is wanted. */
        fun stopOrAsk(context: Context): Boolean {
            if (CaptureService.state.value is CaptureState.Recording) {
                CaptureService.stopRecording(context)
                return true
            }
            CaptureRequests.record.value = true
            return false
        }
    }
}
