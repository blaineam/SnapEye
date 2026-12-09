package com.blainemiller.snapeye.audio

import android.content.Context
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import androidx.annotation.StringRes
import com.blainemiller.snapeye.R
import kotlin.math.log10
import kotlin.math.sqrt

/** What the sound meters show: the real level of the samples being sent or recorded, not an animation. */
object Level {
    private const val FLOOR_DB = -60f

    /** 0 (silence, or -60 dBFS and below) to 1 (full scale) from the RMS of 16-bit little-endian samples. */
    fun ofPcm16(bytes: ByteArray, length: Int = bytes.size): Float {
        val n = length.coerceAtMost(bytes.size) / 2
        if (n == 0) return 0f
        var sum = 0.0
        for (i in 0 until n) {
            val s = ((bytes[2 * i + 1].toInt() shl 8) or (bytes[2 * i].toInt() and 0xff)).toShort().toInt()
            sum += s.toDouble() * s
        }
        val rms = sqrt(sum / n) / 32768.0
        if (rms <= 0.0) return 0f
        return ((20 * log10(rms)).toFloat().coerceIn(FLOOR_DB, 0f) - FLOOR_DB) / -FLOOR_DB
    }

    /** A meter rises at once and falls away over a moment, so a short peak can be read. */
    fun fall(previous: Float, next: Float, keep: Float = 0.85f): Float = maxOf(next, previous * keep)
}

/** One microphone the phone can record from. `device` is null for "Automatic": the phone chooses. */
class AudioInput(val key: String?, val device: AudioDeviceInfo?, @StringRes val kind: Int, val name: String)

/** The microphones Android lists (built in, wired headset, USB, Bluetooth), and the person's choice among them. */
object AudioInputs {
    private const val PREFS = "audio"
    private const val CHOICE = "input"

    private fun kind(type: Int): Int? = when (type) {
        AudioDeviceInfo.TYPE_BUILTIN_MIC -> R.string.input_builtin
        AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES -> R.string.input_wired
        AudioDeviceInfo.TYPE_USB_DEVICE, AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_USB_ACCESSORY -> R.string.input_usb
        AudioDeviceInfo.TYPE_BLUETOOTH_SCO -> R.string.input_bluetooth
        else -> if (Build.VERSION.SDK_INT >= 31 && type == AudioDeviceInfo.TYPE_BLE_HEADSET) R.string.input_bluetooth else null
    }

    /** Stable between plug-ins, which the system's own ids are not. */
    fun keyOf(type: Int, name: String) = "$type:$name"

    /** "Automatic" first, then every microphone the phone has right now. */
    fun list(context: Context): List<AudioInput> {
        val found = context.getSystemService(AudioManager::class.java).getDevices(AudioManager.GET_DEVICES_INPUTS)
            .mapNotNull { d -> kind(d.type)?.let { k -> AudioInput(keyOf(d.type, d.productName?.toString().orEmpty()), d, k, d.productName?.toString().orEmpty()) } }
            .distinctBy { it.key }
        return listOf(AudioInput(null, null, R.string.input_auto, "")) + found
    }

    fun saved(context: Context): String? = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(CHOICE, null)

    fun save(context: Context, key: String?) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().apply { if (key == null) remove(CHOICE) else putString(CHOICE, key) }.apply()
    }

    /** The saved choice if that microphone is connected; otherwise null, and the phone chooses. */
    fun chosen(context: Context): AudioDeviceInfo? = saved(context)?.let { k -> list(context).firstOrNull { it.key == k }?.device }
}
