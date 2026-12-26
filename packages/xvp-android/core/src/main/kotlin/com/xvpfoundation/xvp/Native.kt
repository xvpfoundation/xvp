package com.xvpfoundation.xvp

import android.os.Build
import android.view.Surface
import java.nio.ByteBuffer

/** What to tell an app whose [Native.failure] this is. */
internal fun missingLibrary(cause: UnsatisfiedLinkError): XvpException =
    XvpException.NativeLibrary(Build.SUPPORTED_ABIS.asList(), cause)

/**
 * What Rust does for Kotlin. The other side is `crates/xvp-android/src/exports.rs`. If a name or a type differs, the
 * library does not load.
 *
 * A player is a number here. A call with the number of a closed one does nothing.
 */
internal object Native {

    /** Why the library is not there. Null if it is. The first one who asks loads it. */
    val failure: UnsatisfiedLinkError? by lazy {
        try {
            System.loadLibrary("xvp_android")
            val _ = deviceHandler.post { watchDisplay() }
            null
        } catch (error: UnsatisfiedLinkError) {
            error
        }
    }

    /** Makes a player, or 0 if that did not work. It does something as soon as all of its threads [run]. */
    @JvmStatic external fun create(host: Host): Long

    /** Works for a player, and returns when it is closed. [role] is the ordinal of a [NativePlayer.Role]. */
    @JvmStatic external fun run(player: Long, role: Int)

    /** Takes the first [size] bytes of [message], which is a [Command]. */
    @JvmStatic external fun send(player: Long, message: ByteArray, size: Int)

    /** Takes a part of a download. It waits while there is enough of it, and is false if nobody wants more. */
    @JvmStatic
    external fun received(player: Long, item: Int, id: Int, bytes: ByteArray, from: Int, size: Int): Boolean

    /** The same for a direct buffer. */
    @JvmStatic
    external fun receivedBuffer(player: Long, item: Int, id: Int, buffer: ByteBuffer, from: Int, size: Int): Boolean

    /** The same for a thread that must not wait. False if there is enough of it, too. */
    @JvmStatic
    external fun offered(player: Long, item: Int, id: Int, buffer: ByteBuffer, from: Int, size: Int): Boolean

    /** Shows the pictures on [surface] from now on. It returns when nobody draws on the last one any more. */
    @JvmStatic external fun window(player: Long, surface: Surface?)

    /** Learns on this thread, for all players, when the display shows the next picture. It needs a looper. */
    @JvmStatic external fun watchDisplay()

    /** Where playback is after the command with this number, in nanoseconds. [UNKNOWN] until it is carried out. */
    @JvmStatic external fun position(player: Long, number: Int): Long

    /**
     * How far the ad is, or [UNKNOWN], and then where each part begins and ends that is loaded, all in nanoseconds.
     * Null if the player is closed.
     */
    @JvmStatic external fun progress(player: Long): LongArray?

    /**
     * How it goes with the item that is open. In this order: how often playback had to wait, for how many nanoseconds,
     * the bits per second of what it loads (0 if nobody knows), the bytes in memory, the nanoseconds that are loaded
     * behind the position, the pictures that the display got, those that came too late while somebody could see them, and
     * for how many nanoseconds the clock ran. Null if the player is closed.
     */
    @JvmStatic external fun statistics(player: Long): LongArray?

    /** The sound goes another way now. */
    @JvmStatic external fun route(player: Long)

    /** Ends a player. Its threads let go of everything and return, and nobody waits for that here. */
    @JvmStatic external fun close(player: Long)

    /** Learns what the device decodes, see `DeviceInfo.kt`. Whoever wants a decoder waits for this. */
    @JvmStatic external fun decoders(message: ByteArray, size: Int): Boolean

    /** Whether this device plays a file with this MIME type in UTF-8. It waits for [decoders]. */
    @JvmStatic external fun plays(type: ByteArray, size: Int): Boolean

    /** Whether the add-on with FFmpeg is in the app and fits. The first one who asks loads it. */
    @JvmStatic external fun hasFfmpeg(): Boolean

    /**
     * Reads a list of channels or a podcast that came from [address], see [decodeList] for the answer. There is nothing
     * in it if [text] is itself the playlist of a stream. Null if nobody can read it.
     */
    @JvmStatic external fun playlist(text: ByteArray, size: Int, address: ByteArray, length: Int): ByteArray?

    /** Opens a download from an [Origin], see `DownloadPlan.kt`. The result is its number, or 0 if the state is of no use. */
    @JvmStatic external fun openDownload(origin: ByteArray, size: Int): Long

    /** Tells a download something, or asks it, see [Question]. Null if Rust has not understood it. */
    @JvmStatic external fun askDownload(download: Long, question: ByteArray, size: Int): ByteArray?

    /** Forgets a download. Its files stay. */
    @JvmStatic external fun closeDownload(download: Long)

    /** Waits until nobody draws on [surface] any more, half a second at most. */
    @JvmStatic external fun awaitFree(surface: Surface): Boolean

    /** Nobody knows the [position]. */
    const val UNKNOWN: Long = Long.MIN_VALUE
}
