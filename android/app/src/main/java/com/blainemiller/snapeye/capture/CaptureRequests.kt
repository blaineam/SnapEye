package com.blainemiller.snapeye.capture

import kotlinx.coroutines.flow.MutableStateFlow

/**
 * "Record the screen, please", from the Quick Settings tile. Kept in memory on purpose: an extra on the
 * activity's intent could be set by any other app, and with the screen already shared that would start a
 * recording without the person doing anything.
 */
object CaptureRequests {
    val record = MutableStateFlow(false)
}
