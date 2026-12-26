package com.xvpfoundation.xvp

import kotlin.time.ComparableTimeMark
import kotlin.time.Duration

/**
 * One time that a viewer sees an item, for the statistics. It ends when the item ends, fails or is left. Whoever goes back
 * from the end sees the item once more.
 *
 * @param before what the engine had counted before, because it counts from the opening of the item on
 */
internal class Viewing(
    private var wished: ComparableTimeMark,
    private val before: PlaybackStatistics = PlaybackStatistics(),
) {
    /** From the wish to play to the first picture or sound. */
    var startDelay: Duration? = null
        private set

    /** Whether it is over. [statistics] stay as they are then. */
    val isOver: Boolean
        get() = result != null

    private var result: PlaybackStatistics? = null

    private var reconnectCount = 0
    private var attempt = 0

    /** The viewer wants to play only now, so nobody has waited before. */
    fun wish(now: ComparableTimeMark) {
        if (startDelay == null) wished = now
    }

    /** The first picture or sound was there at [moment]. */
    fun start(moment: ComparableTimeMark): Duration =
        (moment - wished).coerceAtLeast(Duration.ZERO).also { startDelay = it }

    fun hear(news: News.Status) {
        // A status can come again for another command, so only a new attempt counts.
        val isLost = news.phase == News.Status.Phase.Reconnecting
        if (isLost && news.attempt != attempt) reconnectCount++
        attempt = if (isLost) news.attempt else 0
    }

    /**
     * All of it until now. The [engine] has counted most of it, unless it has just gone. The names of the decoders are
     * those of the [item].
     */
    fun statistics(engine: PlaybackStatistics, item: OpenItem): PlaybackStatistics =
        result
            ?: PlaybackStatistics(
                startDelay = startDelay,
                played = (engine.played - before.played).coerceAtLeast(Duration.ZERO),
                stallCount = (engine.stallCount - before.stallCount).coerceAtLeast(0),
                stallTime = (engine.stallTime - before.stallTime).coerceAtLeast(Duration.ZERO),
                reconnectCount = reconnectCount,
                bandwidth = engine.bandwidth,
                receivedBytes = (engine.receivedBytes - before.receivedBytes).coerceAtLeast(0),
                memoryBytes = engine.memoryBytes,
                bufferedAhead = engine.bufferedAhead,
                shownPictures = (engine.shownPictures - before.shownPictures).coerceAtLeast(0),
                droppedPictures = (engine.droppedPictures - before.droppedPictures).coerceAtLeast(0),
                videoDecoder = item.videoDecoder,
                audioDecoder = item.audioDecoder,
            )

    fun end(result: PlaybackStatistics) {
        this.result = result
    }
}
