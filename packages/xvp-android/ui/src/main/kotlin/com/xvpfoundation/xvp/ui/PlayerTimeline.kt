@file:JvmName("PlayerTimelineKt")

package com.xvpfoundation.xvp.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/**
 * A bar to scrub on, with what is loaded, chapters and markers. It runs from left to right in every language.
 *
 * It is as wide as it can be. Playback goes to the place of a finger when the finger leaves, and stays where it is when
 * a list around the bar takes the gesture.
 */
@Composable
public fun PlayerTimeline(
    state: TimelineState,
    modifier: Modifier = Modifier,
    colors: PlayerColors = PlayerColors(),
) {
    Timeline(state, colors, step = 10.seconds, modifier.coversVideo())
}

/** @param step how far an arrow key goes */
@Composable
internal fun Timeline(state: TimelineState, colors: PlayerColors, step: Duration, modifier: Modifier = Modifier) {
    val haptics = LocalHapticFeedback.current
    val interactions = remember { MutableInteractionSource() }
    val isFocused by interactions.collectIsFocusedAsState()
    val isHovered by interactions.collectIsHoveredAsState()
    val growth = animateFloatAsState(if (state.canScrub && (isFocused || isHovered || state.isScrubbing)) 1f else 0f)
    val halo = animateFloatAsState(if (isFocused) 1f else 0f)
    val arrows = remember(state, step) { ArrowKeys(state, step) }
    Box( // a Spacer would have no height, because it takes only fixed ones
        modifier
            .fillMaxWidth()
            .defaultMinSize(minHeight = 48.dp)
            .spoken(state)
            .onFocusChanged { if (!it.isFocused) state.finish() } // the end of a key that is held may go elsewhere
            .onKeyEvent { arrows.onKey(it) || state.onEnter(it) }
            .focusable(enabled = state.canScrub, interactionSource = interactions)
            .hoverable(interactions)
            .systemGestureExclusion() // a finger that begins at the edge of the screen would leave the app
            .pointerInput(state, haptics) { followFinger(state, haptics) }
            .bar(state, colors, growth, halo)
    )
}

/** The button in the middle of a remote control. There is nothing to press here, so it does what it does elsewhere. */
private fun TimelineState.onEnter(event: KeyEvent): Boolean {
    if (event.key != Key.DirectionCenter && event.key != Key.Enter && event.key != Key.NumPadEnter) return false
    if (event.type == KeyEventType.KeyDown && event.nativeKeyEvent.repeatCount == 0) togglePlay()
    return true
}

/** What a screen reader finds: a slider with steps of ten seconds. */
@Composable
private fun Modifier.spoken(state: TimelineState): Modifier {
    val label = stringResource(R.string.xvp_position)
    val live = stringResource(R.string.xvp_live)
    val resources = LocalResources.current
    val locale = currentLocale()
    return semantics {
        contentDescription = label
        val steps = state.spokenSteps
        if (steps == 0) {
            disabled()
            return@semantics
        }
        val step = state.spokenStep
        stateDescription =
            when (val behind = state.spokenStepsBehind) {
                null -> {
                    val place = TimelineState.SpokenStep * step
                    resources.getString(R.string.xvp_position_of, place.asWords(locale), state.length.asWords(locale))
                }
                0 -> live
                else -> (TimelineState.SpokenStep * -behind).asWords(locale)
            }
        // Without the number of steps, one swipe would go through a twentieth of the film.
        progressBarRangeInfo = ProgressBarRangeInfo(step.toFloat(), 0f..steps.toFloat(), steps - 1)
        setProgress { target ->
            state.seekToStep(target.roundToInt())
            true
        }
    }
}

private suspend fun PointerInputScope.followFinger(state: TimelineState, haptics: HapticFeedback) = awaitEachGesture {
    val down = awaitFirstDown()
    if (!state.canScrub) return@awaitEachGesture
    down.consume() // or the player would take it for a tap on the picture
    val inset = Inset.toPx()
    val length = (size.width - 2 * inset).coerceAtLeast(1f)
    state.scrub((down.position.x - inset) / length)
    var isOurs = false // until it is clear that the finger moves sideways, a list may take it
    try {
        while (true) {
            val finger = awaitPointerEvent().changes.find { it.id == down.id } ?: break
            if (abs(finger.position.x - down.position.x) > viewConfiguration.touchSlop) isOurs = true
            if (isOurs) finger.consume()
            if (finger.changedToUpIgnoreConsumed()) {
                state.finish()
                break
            }
            val chapter = state.chapter
            state.scrub((finger.position.x - inset) / length)
            if (state.chapter != chapter) haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
            if (!isOurs && awaitPointerEvent(PointerEventPass.Final).changes.any { it.isConsumed }) break
        }
    } finally {
        state.cancel()
    }
}

/** Reads [growth] and [halo] while drawing. As functions they would make an object for each number. */
private fun Modifier.bar(
    state: TimelineState,
    colors: PlayerColors,
    growth: State<Float>,
    halo: State<Float>,
): Modifier = drawWithCache {
    val left = Inset.toPx()
    val length = size.width - 2 * left
    val parts = partsOf(state, left, length, gap = Gap.toPx(), shortest = ShortestPart.toPx())
    val rail = colors.content.part(0.25f)
    val loaded = colors.content.part(0.5f)
    onDrawBehind {
        val thickness = lerp(Thickness.toPx(), GrownThickness.toPx(), growth.value)
        val played = left + length * state.fraction
        val buffered = maxOf(played, left + length * state.bufferedFraction)
        clipRect(right = played) { drawParts(parts, thickness, colors.accent) }
        clipRect(left = played, right = buffered) { drawParts(parts, thickness, loaded) }
        clipRect(left = buffered) { drawParts(parts, thickness, rail) }
        if (!state.canScrub) return@onDrawBehind
        val thumb = Offset(played, center.y)
        drawCircle(colors.accent, HaloSize.toPx() / 2, thumb, alpha = 0.3f * halo.value)
        drawCircle(colors.accent, lerp(ThumbSize.toPx(), GrownThumbSize.toPx(), growth.value) / 2, thumb)
    }
}

/** Begin and end of each part of the bar, one after the other. */
private fun partsOf(state: TimelineState, left: Float, length: Float, gap: Float, shortest: Float): FloatArray {
    val edges = mutableListOf(left)
    val range = state.range
    val whole = range.endInclusive - range.start
    for (edge in state.edges) {
        val x = left + length * ((edge - range.start) / whole).toFloat()
        // One that is close to another one would only be a stain. This also leaves out what is outside.
        if (x - edges.last() >= shortest && left + length - x >= shortest) edges += x
    }
    edges += left + length
    return FloatArray(2 * (edges.size - 1)) { at ->
        val edge = (at + 1) / 2
        val isOuter = edge == 0 || edge == edges.lastIndex
        val half = if (isOuter) 0f else gap / 2
        if (at % 2 == 0) edges[edge] + half else edges[edge] - half
    }
}

private fun DrawScope.drawParts(parts: FloatArray, thickness: Float, color: Color) {
    val corner = CornerRadius(Thickness.toPx() / 2)
    for (at in parts.indices step 2) {
        drawRoundRect(
            color = color,
            topLeft = Offset(parts[at], center.y - thickness / 2),
            size = Size(parts[at + 1] - parts[at], thickness),
            cornerRadius = corner,
        )
    }
}

private val Thickness = 4.dp
private val GrownThickness = 8.dp
private val ThumbSize = 12.dp
private val GrownThumbSize = 18.dp
private val HaloSize = 32.dp
private val Gap = 2.dp
private val ShortestPart = 6.dp

/** How far the line stays away from the sides, so that the thumb is never cut off. */
internal val Inset = GrownThumbSize / 2
