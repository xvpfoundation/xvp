@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import androidx.annotation.OptIn
import androidx.media3.common.SimpleBasePlayer
import androidx.media3.common.util.UnstableApi
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource

/**
 * A position for one state of Media3. Nothing runs for it: whoever wants to know it asks. It moves as long as its state
 * is the current one. Then it stays where it was, because Media3 tells an app where a jump began.
 *
 * @param now where it is at the start
 * @param end what it cannot pass. Null if nobody knows
 * @param speed how fast it moves, or 0
 * @param read what the player says. Null if the player is somewhere else already, and Media3 does not know it yet
 */
internal class LivePosition(
    private val time: TimeSource,
    now: Duration,
    private val end: Duration?,
    private val speed: Float,
    private val read: () -> Duration?,
) : SimpleBasePlayer.PositionSupplier {
    private var last = now
    private var mark = time.markNow()
    private var isOver = false

    val value: Duration
        get() {
            if (isOver) return last
            val said = read() ?: return expected()
            last = said
            mark = time.markNow()
            return said
        }

    override fun get(): Long = value.inWholeMilliseconds

    fun freeze() {
        if (isOver) return
        last = expected()
        isOver = true
    }

    /** The same if the item is over. The clock can be a little off. */
    fun finish() {
        freeze()
        if (end != null && end - last < END_TOLERANCE) last = end
    }

    private fun expected(): Duration {
        if (speed == 0f) return last
        val moved = last + mark.elapsedNow() * speed.toDouble()
        return if (end == null) moved else maxOf(last, minOf(moved, end))
    }
}

/** How far before its end something can be over. The news of it takes a moment. */
internal val END_TOLERANCE = 0.5.seconds
