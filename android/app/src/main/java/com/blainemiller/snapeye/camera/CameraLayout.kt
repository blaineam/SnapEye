package com.blainemiller.snapeye.camera

/**
 * Where the camera screen puts things (design/CAMERA-SCREEN.md, sections 2 and 9.1). Pure, so it is unit tested;
 * the screen passes sizes in dp.
 */
object CameraLayout {
    enum class Edge { Bottom, End }

    /** The control edge: along the bottom when the window is at least as tall as it is wide, else at the end side. */
    fun controlEdge(widthDp: Float, heightDp: Float): Edge = if (heightDp >= widthDp) Edge.Bottom else Edge.End

    /** A side edge shorter than this holds its four small controls in pairs, above and below the round one. */
    const val SINGLE_COLUMN_MIN_HEIGHT = 360f

    /** At the end side: one column of controls when there is the height for it, otherwise two per row. */
    fun sideInPairs(heightDp: Float): Boolean = heightDp < SINGLE_COLUMN_MIN_HEIGHT

    /**
     * The shape of the picture as it stands on screen: the frame's width over its height after its rotation
     * (90 and 270 swap them). Null until a frame has arrived.
     */
    fun uprightAspect(width: Int, height: Int, rotation: Int): Float? {
        if (width <= 0 || height <= 0) return null
        val r = ((rotation % 360) + 360) % 360
        val turned = r == 90 || r == 270
        return if (turned) height.toFloat() / width else width.toFloat() / height
    }

    /**
     * Fit: the largest size of the given shape inside the window, so the whole picture the computer gets is seen
     * (bands on the long sides). Returns width to height.
     */
    fun fitted(widthDp: Float, heightDp: Float, aspect: Float): Pair<Float, Float> {
        if (aspect <= 0f || widthDp <= 0f || heightDp <= 0f) return widthDp to heightDp
        return if (widthDp / heightDp > aspect) (heightDp * aspect) to heightDp else widthDp to (widthDp / aspect)
    }
}
