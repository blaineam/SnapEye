package com.blainemiller.snapeye.camera

/** The lenses the phone can send as its camera, in the order the menu lists them. */
enum class Lens { Front, Back, UltraWide, Telephoto }

/** One lens the phone has, by the camera library's name for it. */
data class LensOption(val name: String, val lens: Lens)

/** What the camera system says about one camera: which way it faces and its focal length against its sensor's width, in mm. */
data class CameraFacts(val name: String, val front: Boolean, val focalMm: Float?, val sensorWidthMm: Float?)

object Lenses {
    /** A back camera at or under this many mm (35 mm equivalent) is the ultra-wide one; at or over [TELE], the telephoto. */
    const val ULTRA = 20f
    const val TELE = 50f

    /** The lens a camera is. A back camera whose focal length is not known is the ordinary back one. */
    fun lens(c: CameraFacts): Lens {
        if (c.front) return Lens.Front
        val f = c.focalMm ?: return Lens.Back
        val w = c.sensorWidthMm?.takeIf { it > 0f } ?: return Lens.Back
        val equivalent = f * 36f / w
        return when {
            equivalent <= ULTRA -> Lens.UltraWide
            equivalent >= TELE -> Lens.Telephoto
            else -> Lens.Back
        }
    }

    /** The lenses to offer: Front, Back, Ultra Wide, Telephoto, each once (the first camera found for it). */
    fun choices(cameras: List<CameraFacts>): List<LensOption> {
        val byLens = LinkedHashMap<Lens, LensOption>()
        for (c in cameras) byLens.getOrPut(lens(c)) { LensOption(c.name, lens(c)) }
        return Lens.values().mapNotNull { byLens[it] }
    }

    /** More than front and back: there is something to choose from. With two, Flip says it all. */
    fun offersChoice(list: List<LensOption>) = list.size >= 3
}
