package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.math.abs
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Fingers and the mouse on the picture. What happens on a button or on the timeline does not come here. */
internal class PlayerGestures(
    private val player: XvpPlayer,
    private val controls: ControlsState,
    private val timeline: TimelineState,
    private val input: PlayerInput,
    private val feedback: Feedback,
    private val levels: DeviceLevels,
    private val haptics: HapticFeedback,
    private val onTap: () -> Unit,
    private val onDoubleClick: () -> Unit,
    /** Leaves the full screen. Null if it is not there. */
    private val leave: () -> (() -> Unit)?,
) {
    /** When and on which side the last tap was: -1 for the left, 1 for the right, 0 for the middle or a mouse. */
    private var tappedAt = Duration.ZERO
    private var tappedSide = 0
    private var isSeeking = false
    private var toggling: Job? = null

    suspend fun follow(pointers: PointerInputScope) = coroutineScope {
        pointers.awaitEachGesture {
            val down = awaitFirstDown()
            if (currentEvent.buttons.isSecondaryPressed) return@awaitEachGesture
            when (val end = awaitEnd(down)) {
                null -> hold()
                is End.Up -> {
                    onTap()
                    if (down.type == PointerType.Mouse) click(end.at) else tap(end.at, end.x / size.width)
                }
                is End.Swipe ->
                    when {
                        down.type == PointerType.Mouse -> Unit
                        input.swipes -> swipe(end.finger)
                        // From the edge it brings the bars of the system.
                        down.position.y > Edge.toPx() -> leave()?.let { pull(down, it) }
                    }
                End.Lost -> Unit
            }
        }
    }

    /** What becomes of a finger. */
    private sealed interface End {
        class Up(val at: Duration, val x: Float) : End

        /** It goes up or down. */
        class Swipe(val finger: PointerInputChange) : End

        /** It goes sideways, or something around the player wants it. */
        data object Lost : End
    }

    /** Null if the finger stays where it is. */
    private suspend fun AwaitPointerEventScope.awaitEnd(down: PointerInputChange): End? =
        withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
            var end: End? = null
            while (end == null) {
                val finger = awaitPointerEvent().changes.find { it.id == down.id }
                val way = (finger ?: down).position - down.position
                end =
                    when {
                        finger == null || finger.isConsumed -> End.Lost
                        finger.changedToUpIgnoreConsumed() ->
                            End.Up(finger.uptimeMillis.milliseconds, finger.position.x).also { finger.consume() }
                        way.getDistance() <= viewConfiguration.touchSlop -> null
                        abs(way.y) > abs(way.x) -> End.Swipe(finger)
                        else -> End.Lost
                    }
            }
            end
        }

    /** The sides go back and forward with the second tap. So only the middle can answer to the first one at once. */
    private fun CoroutineScope.tap(at: Duration, place: Float) {
        val canSeek = input.seekStep > Duration.ZERO && timeline.canScrub
        val side = if (!canSeek) 0 else if (place < SideWidth) -1 else if (place > 1 - SideWidth) 1 else 0
        val patience = if (isSeeking) Feedback.SeekTime else DoubleTapTime
        isSeeking = side != 0 && side == tappedSide && at - tappedAt < patience
        tappedAt = at
        tappedSide = side
        toggling?.cancel()
        when {
            isSeeking -> {
                haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
                player.seekBy(input.seekStep * side)
                feedback.seeked(input.seekStep * side)
            }
            side == 0 -> controls.toggle()
            else ->
                toggling = launch {
                    delay(DoubleTapTime)
                    controls.toggle()
                }
        }
    }

    private fun click(at: Duration) {
        player.togglePlay()
        if (at - tappedAt < DoubleTapTime) onDoubleClick() // and the second click has undone the first
        tappedAt = at
        tappedSide = 0
    }

    /** Plays faster until the finger leaves. */
    private suspend fun AwaitPointerEventScope.hold() {
        val state = player.state.value
        val isAtEdge = timeline.behindLive == Duration.ZERO
        if (input.holdSpeed == 1f || !state.isPlaying || state.ad != null || isAtEdge) return
        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
        controls.hide()
        feedback.speed = input.holdSpeed
        player.setSpeed(input.holdSpeed)
        try {
            do {
                val event = awaitPointerEvent()
                event.changes.forEach { it.consume() }
            } while (event.changes.any { it.pressed })
        } finally {
            player.setSpeed(state.speed)
            feedback.speed = null
        }
    }

    /** From the bottom to the top is all of it. */
    private suspend fun AwaitPointerEventScope.swipe(first: PointerInputChange) {
        val isVolume = first.position.x > size.width / 2
        if (isVolume && !levels.canSetVolume) return
        var value = if (isVolume) levels.volume else levels.brightness
        var finger: PointerInputChange? = first
        while (finger != null && finger.pressed) {
            value = (value + (finger.previousPosition.y - finger.position.y) / size.height).coerceIn(0f, 1f)
            finger.consume()
            if (isVolume) levels.volume = value else levels.brightness = value
            feedback.changed(if (isVolume) Feedback.Level.Volume else Feedback.Level.Brightness, value)
            finger = awaitPointerEvent().changes.find { it.id == first.id }
        }
    }

    /** Down is the way out of the full screen, and it is enough to go a part of it. */
    private suspend fun AwaitPointerEventScope.pull(down: PointerInputChange, leave: () -> Unit) {
        val way = minOf(PullWay.toPx(), size.height / 4f)
        while (true) {
            val finger = awaitPointerEvent().changes.find { it.id == down.id } ?: return
            if (finger.isConsumed || !finger.pressed) return
            finger.consume()
            if (finger.position.y - down.position.y < way) continue
            haptics.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
            return leave()
        }
    }

    private companion object {
        /** A part of the width. */
        const val SideWidth = 0.4f
        val DoubleTapTime = 300.milliseconds
        val Edge = 40.dp
        val PullWay = 96.dp
    }
}
