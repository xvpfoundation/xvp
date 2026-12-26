package com.xvpfoundation.xvp

import android.content.Context
import android.graphics.SurfaceTexture
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.os.Parcel
import android.view.Surface

/**
 * What Rust asks of Kotlin. The other side is `crates/xvp-android/src/host.rs`.
 *
 * Rust keeps this until the last thread of the player has ended. So it must not hold on to anything that an app has
 * already let go of.
 *
 * @param attributes what the sound is, for Android
 * @param listener takes the news, on the thread that decides. It should not take long
 */
internal class Host(
    private val context: Context,
    private val attributes: AudioAttributes,
    private val listener: (News) -> Unit,
) {
    /** The number of the player in Rust. */
    @Volatile var player: Long = 0

    /** Where the app wants the sound to go. */
    @Volatile private var device: AudioDeviceInfo? = null

    /** What plays now. */
    @Volatile private var sound: SoundDevice? = null

    /** Lets all sound go to [device] from now on. Null leaves that to Android. */
    fun route(device: AudioDeviceInfo?) {
        this.device = device
        sound?.route(device)
    }

    @UsedByNative
    fun tell(message: ByteArray) {
        News.decode(message)?.let(listener)
    }

    /** Opens a sound device. Null if there is none for this. */
    @UsedByNative
    fun openSound(rate: Int, channels: Int, mask: Int, isFloat: Boolean): SoundDevice? {
        val shape = SoundShape(rate, channels, mask, isFloat)
        val opened = SoundDevice.open(context, attributes, shape) { Native.route(player) } ?: return null
        // In this order, so that a call of `route` at the same time is not lost.
        sound = opened
        device?.let(opened::route)
        return opened
    }

    /** Makes a surface that shows nothing. Null if there is none left. */
    @UsedByNative
    fun openPlaceholder(): Placeholder? = Placeholder.open()

    /**
     * Makes another object for the same surface. The one of the app remembers whether a processor or a decoder has drawn
     * on it, and takes nothing from the other one after that. A copy takes that memory along when it goes.
     *
     * @param surface an object that Rust has made for this call only, so this lets go of it
     */
    @UsedByNative
    fun copy(surface: Surface): Surface {
        val parcel = Parcel.obtain()
        try {
            surface.writeToParcel(parcel, 0)
            parcel.setDataPosition(0)
            return Surface.CREATOR.createFromParcel(parcel)
        } finally {
            parcel.recycle()
            surface.release()
        }
    }
}

/** A surface that shows nothing. A decoder goes on with it while the view is away. */
internal class Placeholder private constructor(private val texture: SurfaceTexture) : Surface(texture) {

    @UsedByNative
    fun leave() {
        release()
        texture.release()
    }

    companion object {
        /** Null if there is none left. */
        fun open(): Placeholder? =
            try {
                Placeholder(SurfaceTexture(false))
            } catch (_: OutOfResourcesException) {
                null
            }
    }
}
