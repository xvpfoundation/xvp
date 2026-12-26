package com.xvpfoundation.xvp

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRouting
import android.media.AudioTimestamp
import android.media.AudioTrack
import android.media.PlaybackParams
import android.os.Build
import java.nio.ByteBuffer

/**
 * How sound lies in memory.
 *
 * @property mask which speakers the channels are for, as an [AudioFormat] counts them. 0 if nobody knows
 */
internal data class SoundShape(val rate: Int, val channels: Int, val mask: Int, val isFloat: Boolean) {

    val encoding: Int
        get() = if (isFloat) AudioFormat.ENCODING_PCM_FLOAT else AudioFormat.ENCODING_PCM_16BIT

    /** The bytes of one frame, which has a sample for each channel. */
    val frame: Int
        get() = channels * if (isFloat) Float.SIZE_BYTES else Short.SIZE_BYTES

    fun frames(milliseconds: Int): Int = (rate.toLong() * milliseconds / 1000).toInt()
}

/**
 * An [AudioTrack] for the thread in Rust that plays the sound. No other thread uses it, except for [route] with a device.
 *
 * Any call can take a second when the sound goes another way, because Android then makes a new track inside of it.
 */
internal class SoundDevice
private constructor(
    private val track: AudioTrack,
    private val attributes: AudioAttributes,
    private val manager: AudioManager?,
    /** It begins to play once it has so many frames. */
    private val start: Int,
    onRoute: () -> Unit,
) {
    private val listener = AudioRouting.OnRoutingChangedListener { onRoute() }
    private val capacity = track.bufferCapacityInFrames
    private val stamp = AudioTimestamp()
    private var heard = 0L
    private var taken = 0L

    /** Whether it takes only little, so that it begins soon. */
    private var isSmall = false

    init {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            track.setStartThresholdInFrames(start)
        } else {
            shrink()
        }
        track.addOnRoutingChangedListener(listener, null)
    }

    /** Takes as much as fits from a part of [buffer], and says how much that was. Below 0 it is gone for good. */
    @UsedByNative
    fun write(buffer: ByteBuffer, from: Int, until: Int): Int {
        buffer.window(from, until)
        grow()
        return track.write(buffer, until - from, AudioTrack.WRITE_NON_BLOCKING)
    }

    @UsedByNative
    fun play() {
        track.play()
    }

    /** Falls silent at once, and forgets everything that it has. */
    @UsedByNative
    fun clear() {
        track.pause()
        track.flush()
        heard = 0
        taken = 0
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) shrink()
    }

    /** Plays so many times as fast and as high. Not every device can do that. */
    @UsedByNative
    fun speed(speed: Float, pitch: Float): Boolean =
        try {
            track.playbackParams =
                PlaybackParams()
                    .setSpeed(speed)
                    .setPitch(pitch)
                    .setAudioFallbackMode(PlaybackParams.AUDIO_FALLBACK_MODE_FAIL)
            true
        } catch (_: IllegalArgumentException) {
            false
        }

    /** When somebody heard the last of [frames], in the time of [System.nanoTime]. 0 if nobody knows. */
    @UsedByNative
    fun heard(): Long {
        if (!track.getTimestamp(stamp)) return 0
        heard = follow(heard, stamp.framePosition.toInt())
        return stamp.nanoTime
    }

    /** What the last call of [heard] was about. */
    @UsedByNative fun frames(): Long = heard

    /** How many frames it has begun to play since the last [clear]. */
    @UsedByNative
    fun taken(): Long {
        taken = follow(taken, track.playbackHeadPosition)
        return taken
    }

    @UsedByNative
    fun volume(volume: Float) {
        track.setVolume(volume)
    }

    /** Goes to [device] from now on. Null leaves that to Android. Any thread can call this, also after [close]. */
    fun route(device: AudioDeviceInfo?) {
        if (!track.setPreferredDevice(device)) logWarning("Android does not let the sound go there")
    }

    /** Where the sound goes: the kind of an [AudioDeviceInfo] in the lowest byte, its number above. 0 if nobody knows. */
    @UsedByNative
    fun route(): Long {
        val device = track.routedDevice ?: expected() ?: return 0
        return device.id.toLong() shl Byte.SIZE_BITS or (device.type.toLong() and 0xff)
    }

    @UsedByNative
    fun close() {
        track.removeOnRoutingChangedListener(listener)
        // Without this the last sound can end with a click.
        track.pause()
        track.flush()
        track.release()
    }

    /** Where Android will send the sound. The track itself knows that only while it plays. */
    private fun expected(): AudioDeviceInfo? {
        val manager = manager ?: return null
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            return manager.getAudioDevicesForAttributes(attributes).firstOrNull()
        }
        // What somebody has connected comes before what is built in.
        return manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS).minByOrNull {
            when (it.type) {
                AudioDeviceInfo.TYPE_BLUETOOTH_A2DP -> 0
                AudioDeviceInfo.TYPE_USB_HEADSET,
                AudioDeviceInfo.TYPE_WIRED_HEADSET,
                AudioDeviceInfo.TYPE_WIRED_HEADPHONES -> 1
                AudioDeviceInfo.TYPE_HDMI -> 2
                AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> 3
                else -> 4
            }
        }
    }

    /** Before Android 12 a track begins when it is full, so it is made small for the start. */
    private fun shrink() {
        isSmall = track.setBufferSizeInFrames(start) in 0..<capacity
    }

    /** It has begun, and can take more. */
    private fun grow() {
        if (!isSmall || track.playbackHeadPosition == 0) return
        track.setBufferSizeInFrames(capacity)
        isSmall = false
    }

    companion object {
        /** Rust keeps 0.4 s in it, which is so much media at four times the speed. */
        private const val ROOM = 1600

        /** But no more memory than this, unless Android asks for more. All tracks of an app share some megabytes. */
        private const val MOST = 1 shl 20

        /** How much it needs to begin. Rust gives it 60 ms at least. */
        private const val START = 40

        /** Opens a device. Null if there is none for this. [onRoute] runs on the main thread when the sound goes another way. */
        fun open(context: Context, attributes: AudioAttributes, shape: SoundShape, onRoute: () -> Unit): SoundDevice? {
            val manager = context.getSystemService(AudioManager::class.java)
            for (format in formats(shape)) {
                try {
                    val track = track(context, attributes, shape, format)
                    val start = shape.frames(START).coerceIn(1, track.bufferCapacityInFrames)
                    return SoundDevice(track, attributes, manager, start, onRoute)
                } catch (error: IllegalArgumentException) {
                    logDebug("No sound device for $shape", error)
                } catch (error: UnsupportedOperationException) {
                    logDebug("No sound device for $shape", error)
                }
            }
            return null
        }

        /** The ways to say which channel is which, the best one first. */
        private fun formats(shape: SoundShape): Sequence<AudioFormat> = sequence {
            val format = { AudioFormat.Builder().setSampleRate(shape.rate).setEncoding(shape.encoding) }
            when {
                // Both sides play it. The number of the speaker in the middle is not allowed here.
                shape.channels == 1 -> yield(format().setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
                shape.mask != 0 -> yield(format().setChannelMask(shape.mask).build())
            }
            // The first channel goes to the first speaker, and so on.
            yield(format().setChannelIndexMask((1 shl shape.channels) - 1).build())
        }

        private fun track(
            context: Context,
            attributes: AudioAttributes,
            shape: SoundShape,
            format: AudioFormat,
        ): AudioTrack {
            // Four times the speed needs four times of what Android wants at least.
            val stereo = AudioTrack.getMinBufferSize(shape.rate, AudioFormat.CHANNEL_OUT_STEREO, shape.encoding)
            val least = stereo.coerceAtLeast(0) / 2 * shape.channels * 4
            val usual = shape.frames(ROOM) * shape.frame
            val builder =
                AudioTrack.Builder()
                    .setAudioAttributes(attributes)
                    .setAudioFormat(format)
                    .setBufferSizeInBytes(maxOf(least, minOf(usual, MOST / shape.frame * shape.frame)))
            // For stereo Android chooses this by itself.
            if (shape.channels > 2) builder.setPerformanceMode(AudioTrack.PERFORMANCE_MODE_POWER_SAVING)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) builder.setContext(context)
            return builder.build()
        }

        /** Goes on counting where a counter of 32 bits begins again, as it does once a day. */
        private fun follow(last: Long, counter: Int): Long = last + (counter - last.toInt())
    }
}
