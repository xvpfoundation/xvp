package com.xvpfoundation.xvp

import androidx.compose.runtime.Immutable
import java.util.Objects
import kotlin.time.Duration

/** How playback of one item went. */
@Immutable
public class PlaybackStatistics(
    /**
     * From the wish to play to the first picture on the screen or the first sound from the device. If the item was opened
     * without that wish, it counts from there. Null if nothing came.
     */
    public val startDelay: Duration? = null,
    /** For how long there was something to see or to hear. Pauses and all waiting are left out. */
    public val played: Duration = Duration.ZERO,
    /** How often it had to wait after it had begun, not counting seeks. */
    public val stallCount: Int = 0,
    /** How long all of these took together. */
    public val stallTime: Duration = Duration.ZERO,
    /** How often it had to connect again. */
    public val reconnectCount: Int = 0,
    /**
     * Bits per second that the [MediaLoader] brought lately. Null if nobody knows, and for media that needs none, see
     * [receivedBytes].
     */
    public val bandwidth: Long? = null,
    /**
     * Bytes that came from the [MediaLoader], also if it has them from a disk, as that of `xvp-android-downloads` can. Files
     * and assets of this device do not pass it, so they do not count.
     */
    public val receivedBytes: Long = 0,
    /** Bytes of media in memory. */
    public val memoryBytes: Long = 0,
    /** How much is loaded ahead of the position. */
    public val bufferedAhead: Duration = Duration.ZERO,
    /** Pictures that the display got. */
    public val shownPictures: Long = 0,
    /** Pictures that came too late to be shown while somebody could see them. */
    public val droppedPictures: Long = 0,
    /** Such as `c2.qti.hevc.decoder`. Null if there is none. */
    public val videoDecoder: String? = null,
    /** Such as `c2.android.aac.decoder`. Null if there is none. */
    public val audioDecoder: String? = null,
) {
    override fun equals(other: Any?): Boolean =
        this === other ||
            other is PlaybackStatistics &&
                startDelay == other.startDelay &&
                played == other.played &&
                stallCount == other.stallCount &&
                stallTime == other.stallTime &&
                reconnectCount == other.reconnectCount &&
                bandwidth == other.bandwidth &&
                receivedBytes == other.receivedBytes &&
                memoryBytes == other.memoryBytes &&
                bufferedAhead == other.bufferedAhead &&
                shownPictures == other.shownPictures &&
                droppedPictures == other.droppedPictures &&
                videoDecoder == other.videoDecoder &&
                audioDecoder == other.audioDecoder

    override fun hashCode(): Int =
        Objects.hash(
            startDelay,
            played,
            stallCount,
            stallTime,
            reconnectCount,
            bandwidth,
            receivedBytes,
            memoryBytes,
            bufferedAhead,
            shownPictures,
            droppedPictures,
            videoDecoder,
            audioDecoder,
        )

    override fun toString(): String =
        "PlaybackStatistics(startDelay=$startDelay, played=$played, stallCount=$stallCount, stallTime=$stallTime, " +
            "reconnectCount=$reconnectCount, bandwidth=$bandwidth, receivedBytes=$receivedBytes, " +
            "memoryBytes=$memoryBytes, bufferedAhead=$bufferedAhead, shownPictures=$shownPictures, " +
            "droppedPictures=$droppedPictures, videoDecoder=$videoDecoder, audioDecoder=$audioDecoder)"
}
