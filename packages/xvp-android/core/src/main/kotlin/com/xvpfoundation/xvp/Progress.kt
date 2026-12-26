package com.xvpfoundation.xvp

import androidx.compose.runtime.Immutable
import java.util.Objects
import kotlin.time.Duration
import kotlin.time.Instant

/** Everything about a player that moves by itself, all of one moment. */
@Immutable
public class Progress(
    /** The item that the numbers belong to. */
    public val media: Media? = null,
    /** Where playback is, or where the last seek goes, as a time of the media. It stands still during an ad. */
    public val position: Duration = Duration.ZERO,
    /** Where a viewer can go. It moves on in a live stream, and is the clip if [Media.clip] is set. */
    public val range: ClosedRange<Duration> = Duration.ZERO..Duration.ZERO,
    buffered: List<ClosedRange<Duration>> = emptyList(),
    /** Where [XvpPlayer.seekToLive] goes. Null if the media is not live. */
    public val liveEdge: Duration? = null,
    /** The date at position zero, if the stream says it. */
    public val startDate: Instant? = null,
    /** How far the ad is. Null if there is none. */
    public val adPosition: Duration? = null,
) {
    /** What is loaded, in order. */
    public val buffered: List<ClosedRange<Duration>> = buffered.frozen()

    /** [position] as a part of [range], from 0 to 1. For a slider. It is 0 while the range is empty or has no end. */
    public val fraction: Float
        get() = length?.let { ((position - range.start) / it).toFloat().coerceIn(0f, 1f) } ?: 0f

    /** Where the media ends that is here without a gap from [position] on. That is [position] if there is none. */
    public val bufferedUntil: Duration
        get() {
            var end = position
            for (part in buffered) {
                if (part.start > end) break
                end = maxOf(end, part.endInclusive)
            }
            return end
        }

    /** How far [position] is behind [liveEdge], and never less than zero. Null if the media is not live. */
    public val behindLive: Duration?
        get() = liveEdge?.let { if (it > position) it - position else Duration.ZERO }

    /** How long [range] is. Null if a part of it is no place, because it is empty or has no end. */
    private val length: Duration?
        get() =
            if (range.start.isInfinite() || range.endInclusive.isInfinite()) null
            else (range.endInclusive - range.start).takeIf { it.isPositive() }

    /**
     * The other way round: the position for a place on a slider. Out of range becomes the nearest one. While [range] is
     * empty or has no end, it is [position], so that a seek to it stays there.
     */
    public fun positionAt(fraction: Float): Duration {
        val part = fraction.part("fraction").toDouble()
        return length?.let { range.start + it * part } ?: position
    }

    /**
     * The position at which something happened, such as a goal. It can lie outside of [range]. Null if the stream has
     * no dates.
     */
    public fun positionAt(date: Instant): Duration? = startDate?.let { date - it }

    /** When [position] was filmed. Null if the stream has no dates. */
    public fun dateAt(position: Duration): Instant? = startDate?.plus(position)

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is Progress &&
                position == other.position &&
                range == other.range &&
                buffered == other.buffered &&
                liveEdge == other.liveEdge &&
                startDate == other.startDate &&
                adPosition == other.adPosition &&
                media == other.media

    override fun hashCode(): Int = Objects.hash(media, position, range, buffered, liveEdge, startDate, adPosition)

    override fun toString(): String =
        "Progress(media=$media, position=$position, range=$range, buffered=$buffered, liveEdge=$liveEdge, " +
            "startDate=$startDate, adPosition=$adPosition)"
}
