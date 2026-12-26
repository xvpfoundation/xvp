package com.xvpfoundation.xvp.ui

import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

/** Left and right on the timeline. One press is a [step]. A key that is held runs along the bar until it is let go. */
internal class ArrowKeys(private val timeline: TimelineState, private val step: Duration) {
    private var last = Duration.ZERO

    /** Whether the key was one for the timeline. */
    fun onKey(event: KeyEvent): Boolean {
        val direction =
            when (event.key) {
                Key.DirectionLeft -> -1
                Key.DirectionRight -> 1
                else -> return false
            }
        if (event.isCtrlPressed || event.isAltPressed || event.isMetaPressed) return false
        if (!timeline.canScrub || step == Duration.ZERO) return false
        val native = event.nativeKeyEvent
        val now = native.eventTime.milliseconds
        when {
            event.type == KeyEventType.KeyUp -> timeline.finish()
            native.repeatCount == 0 -> timeline.seekBy(step * direction)
            else -> run(direction, held = now - native.downTime.milliseconds, time = now - last)
        }
        last = now
        return true
    }

    /** @param held for how long the key is down. @param time since the last event of it */
    private fun run(direction: Int, held: Duration, time: Duration) {
        val whole = if (held < Patience) SlowRun else FastRun
        val perSecond = maxOf(1.seconds / whole, LeastRun / timeline.length)
        val part = time.coerceAtMost(LongestGap) / 1.seconds * perSecond
        timeline.scrub(timeline.fraction + direction * part.toFloat())
    }

    private companion object {
        /** How long it takes from one end of the bar to the other, at first and when the key stays down. */
        val SlowRun = 60.seconds
        val FastRun = 20.seconds
        val Patience = 1500.milliseconds

        /** In a short film the bar would hardly move. So far it goes in a second at least. */
        val LeastRun = 20.seconds

        /** Android sends the first repetition late, and that is no reason to jump. */
        val LongestGap = 100.milliseconds
    }
}
