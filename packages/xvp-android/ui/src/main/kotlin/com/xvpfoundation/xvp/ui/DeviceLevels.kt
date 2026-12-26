package com.xvpfoundation.xvp.ui

import android.content.Context
import android.media.AudioManager
import android.provider.Settings
import android.view.Window
import android.view.WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
import kotlin.math.roundToInt

/** The volume of the device and the brightness of the [window], both from 0 to 1. */
internal class DeviceLevels(private val context: Context, private val window: Window?) {

    private val audio
        get() = context.getSystemService(AudioManager::class.java)

    /** False on most TVs, where the receiver has the volume. */
    val canSetVolume: Boolean
        get() = !audio.isVolumeFixed

    var volume: Float
        get() = audio.run { getStreamVolume(AudioManager.STREAM_MUSIC) / loudest.toFloat() }
        set(value) = audio.run { setStreamVolume(AudioManager.STREAM_MUSIC, (value * loudest).roundToInt(), 0) }

    private val AudioManager.loudest
        get() = getStreamMaxVolume(AudioManager.STREAM_MUSIC)

    /** It belongs to the window, so it needs no permission, and the rest of the device stays as it is. */
    var brightness: Float
        get() {
            val own = window?.attributes?.screenBrightness ?: BRIGHTNESS_OVERRIDE_NONE
            if (own >= 0) return own
            val ofDevice = Settings.System.getInt(context.contentResolver, Settings.System.SCREEN_BRIGHTNESS, 128)
            return ofDevice / 255f
        }
        set(value) {
            val window = window ?: return
            // At zero some devices switch the light off.
            window.attributes = window.attributes.apply { screenBrightness = value.coerceAtLeast(0.01f) }
        }

    /** The device decides again. */
    fun resetBrightness() {
        val window = window ?: return
        window.attributes = window.attributes.apply { screenBrightness = BRIGHTNESS_OVERRIDE_NONE }
    }
}
