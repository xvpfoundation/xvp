package com.xvpfoundation.xvp

import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Instant
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.withTimeoutOrNull

/** Where playback is, for whoever asks. Each change makes a new one, so nobody needs a lock to read it. */
@OptIn(InternalXvpApi::class)
internal class Place(
    val media: Media? = null,
    /** The command that has opened the item. */
    private val opening: Int? = null,
    /** The last command that moves. */
    val number: Int = 0,
    /** Where that goes. */
    val goal: Duration = Duration.ZERO,
    /** Whether the engine talks about this item, and no longer about the one before. */
    val isThere: Boolean = false,
    val range: ClosedRange<Duration> = Duration.ZERO..Duration.ZERO,
    /** Whether the [range] is that of the media. As long as nobody knows that, playback can be outside of it. */
    isRangeKnown: Boolean = false,
    val liveEdge: Duration? = null,
    val startDate: Instant? = null,
) {
    /** Whether the engine has heard of the item. */
    val isOpen: Boolean
        get() = opening != null

    // Plain numbers, because a range has its durations as objects. A live stream has no bounds here: whoever has paused
    // for long is behind the window.
    private val hasBounds = isRangeKnown && liveEdge == null
    private val first = if (hasBounds) range.start.inWholeNanoseconds else Long.MIN_VALUE
    private val last = if (hasBounds) range.endInclusive.inWholeNanoseconds else Long.MAX_VALUE

    /** What the engine has loaded, and how far the ad is. */
    fun loaded(engine: PlayerEngine): Loaded =
        if (isThere && engine.hasOpened(opening)) engine.loaded() else Loaded()

    /** The position now. Makes no object. */
    fun position(engine: PlayerEngine): Duration {
        if (!isThere) return goal
        val position = engine.position(number)
        // The clock can run a little over the end of a clip.
        return if (position == Native.UNKNOWN) goal else position.coerceIn(first, last).nanoseconds
    }
}

/** Whether the engine has opened the item with this [number]. Until then it still speaks about the one before. */
@OptIn(InternalXvpApi::class)
internal fun PlayerEngine.hasOpened(number: Int?): Boolean = number != null && position(number) != Native.UNKNOWN

/** How the position moves from now on. Whoever waits for it to reach a place has to think again when this changes. */
internal data class Motion(
    val item: OpenItem? = null,
    /** Another one for each command that moves. */
    val number: Int = 0,
    /** Another one when the range changes, as in a live stream every few seconds. */
    val timeline: News.Timeline? = null,
    /** While there is one, its own position moves, and that of the item stands still. */
    val ad: Ad? = null,
    /** 0 while the clock stands still. */
    val speed: Float = 0f,
    /** The player is closed, and nothing moves any more. */
    val isOver: Boolean = false,
)

/** See [XvpPlayer.progress]. Nothing wakes up while nothing moves. It ends with the player. */
internal fun progressOf(motions: StateFlow<Motion>, every: Duration, progress: () -> Progress): Flow<Progress> = flow {
    val step = maxOf(every, SHORTEST_STEP).inWholeNanoseconds
    var before: Motion? = null
    var steps = 0L
    while (true) {
        val motion = motions.value
        if (motion.isOver) return@flow
        val now = progress()
        val position = (now.adPosition ?: now.position).inWholeNanoseconds
        val isElsewhere = motion.copy(speed = 0f) != before?.copy(speed = 0f)
        if (isElsewhere || position.floorDiv(step) != steps) emit(now)
        before = motion
        steps = position.floorDiv(step)
        if (motion.speed == 0f) {
            val _ = motions.first { it != motion }
        } else {
            // The clock of the sound is a little off that of the device. Better a moment late than many times early.
            val rest = ((step - position.mod(step)) / motion.speed.toDouble()).toLong().nanoseconds
            val _ = withTimeoutOrNull(maxOf(rest, SHORTEST_WAIT)) { motions.first { it != motion } }
        }
    }
}

/**
 * See [XvpPlayer.statistics]. While nothing plays, the numbers can still change, because media arrives. Once they do not,
 * nothing wakes up until something moves. It ends with the player.
 */
internal fun statisticsOf(
    motions: StateFlow<Motion>,
    every: Duration,
    statistics: () -> PlaybackStatistics,
): Flow<PlaybackStatistics> = flow {
    var before: PlaybackStatistics? = null
    while (true) {
        val motion = motions.value
        if (motion.isOver) return@flow
        val now = statistics()
        val isNew = now != before
        if (isNew) emit(now)
        before = now
        if (isNew || motion.speed != 0f) {
            val _ = withTimeoutOrNull(maxOf(every, SHORTEST_STEP)) { motions.first { it.isOver } }
        } else {
            val _ = motions.first { it != motion }
        }
    }
}

private val SHORTEST_STEP = 50.milliseconds
private val SHORTEST_WAIT = 5.milliseconds
