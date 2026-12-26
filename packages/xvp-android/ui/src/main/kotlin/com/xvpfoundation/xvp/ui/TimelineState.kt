@file:JvmName("TimelineStateKt")

package com.xvpfoundation.xvp.ui

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.annotation.FrequentlyChangingValue
import androidx.compose.runtime.annotation.RememberInComposition
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.xvpfoundation.xvp.Chapter
import com.xvpfoundation.xvp.Marker
import com.xvpfoundation.xvp.Progress
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.math.ceil
import kotlin.math.round
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** Where playback is, as state for Compose. It changes only when something that it shows has changed. */
@Stable
public class TimelineState @RememberInComposition constructor(private val player: XvpPlayer) {

    private var state by mutableStateOf(player.state.value)
    private var progress by mutableStateOf(player.progress())

    /** Counts up when a bar has to be drawn again. */
    private var moment by mutableIntStateOf(0)

    /** Whether somebody has drawn a bar since [moment] changed. Without a bar on the screen nothing has to run. */
    private val isWatched = MutableStateFlow(false)

    /** The finger, from 0 to 1. Not as a position, because a live stream goes on under it. */
    private var finger by mutableFloatStateOf(0f)

    /** Whether somebody looks for a place, from [scrub] on until [finish] or [cancel]. */
    public var isScrubbing: Boolean by mutableStateOf(false)
        private set

    /** The position in whole seconds, for a text. While somebody scrubs, the place under the finger. */
    public val time: Duration by derivedStateOf { place.floor() }

    /** Where a viewer can go, in whole seconds. */
    public val range: ClosedRange<Duration> by derivedStateOf {
        progress.range.start.floor()..progress.range.endInclusive.floor()
    }

    /** Whole seconds behind the live edge, 0 close to it. Null if the media is not live. */
    public val behindLive: Duration? by derivedStateOf {
        progress.liveEdge?.let { edge -> (edge - place).floor().takeIf { it >= CloseToLive } ?: Duration.ZERO }
    }

    internal val isAtLiveEdge: Boolean by derivedStateOf { behindLive == Duration.ZERO }

    /** Whole seconds until the ad is over. Null if there is none, or if nobody knows. */
    internal val adTimeLeft: Duration? by derivedStateOf {
        val whole = state.ad?.duration
        val done = progress.adPosition
        if (whole == null || done == null) null
        else ceil((whole - done) / 1.seconds).coerceAtLeast(0.0).seconds // it says 1 and not 0 in the last second
    }

    /** The chapter at this place. */
    public val chapter: Chapter? by derivedStateOf {
        state.chapters.findLast { it.start <= place && place < (it.end ?: Duration.INFINITE) }
    }

    /** The marker at this place, for a button such as "Skip intro". */
    public val marker: Marker? by derivedStateOf {
        state.media?.markers?.find { it.start <= place && place < (it.end ?: Duration.INFINITE) }
    }

    /** The place under the finger, or that of the last whole second. */
    private val place: Duration
        get() = if (isScrubbing) progress.positionAt(finger) else progress.position

    internal val isLive: Boolean by derivedStateOf { progress.liveEdge != null }
    internal val length: Duration by derivedStateOf { progress.range.let { it.endInclusive - it.start } }

    /** Where the bar begins. Null if it stands for a live stream, or for nothing. */
    private val start: Duration? by derivedStateOf {
        progress.range.start.takeIf { progress.liveEdge == null && length.isPositive() && length.isFinite() }
    }

    /** Whether there are places to go to. An ad has none, and a live stream that keeps hardly anything neither. */
    internal val canScrub: Boolean by derivedStateOf {
        val isLongEnough = if (progress.liveEdge == null) length.isPositive() else length >= ShortestLiveRange
        state.ad == null && isLongEnough && length.isFinite()
    }

    /** Where chapters and markers begin and end, in their order. A bar has gaps there. */
    internal val edges: List<Duration> by derivedStateOf {
        val markers = state.media?.markers.orEmpty()
        buildList {
                state.chapters.forEach { addAll(listOfNotNull(it.start, it.end)) }
                markers.forEach { addAll(listOfNotNull(it.start, it.end)) }
            }
            .sorted()
    }

    /** How many steps of a screen reader the bar has. */
    internal val spokenSteps: Int by derivedStateOf { if (canScrub) (length / SpokenStep).toInt() else 0 }

    /** The step at which playback is. A screen reader speaks whenever it changes, so it is not the exact place. */
    internal val spokenStep: Int by derivedStateOf {
        ((place - progress.range.start) / SpokenStep).toInt().coerceIn(0, spokenSteps)
    }

    /** How many steps that is behind the live edge. Null if the media is not live. */
    internal val spokenStepsBehind: Int? by derivedStateOf { behindLive?.let { ceil(it / SpokenStep).toInt() } }

    /** The position from 0 to 1. Read it while drawing, not in a composition. */
    @get:FrequentlyChangingValue
    public val fraction: Float
        get() {
            watch()
            if (isScrubbing) return finger
            // The range of a live stream moves with the position, so only the two of one moment say where it is.
            val start = start ?: return standing
            return ((player.position() - start) / length).toFloat().coerceIn(0f, 1f)
        }

    // The newest part of a live stream is a little ahead of what plays, and nobody can go there.
    private val standing: Float by derivedStateOf { if (isAtLiveEdge) 1f else progress.fraction }

    /** How far the media is loaded, from 0 to 1. Read it while drawing, not in a composition. */
    @get:FrequentlyChangingValue
    public val bufferedFraction: Float
        get() {
            watch()
            return buffered
        }

    // In steps that one can see, so that a bar is not drawn for nothing.
    private val buffered: Float by derivedStateOf {
        val exact = Progress(position = progress.bufferedUntil, range = progress.range).fraction
        round(exact * Steps) / Steps
    }

    /** A picture of the place under the finger. Null if there is none. */
    public val preview: ImageBitmap?
        get() = if (isScrubbing) previews.picture else null

    private val previews = Previews { player.thumbnail(progress.positionAt(it))?.asImageBitmap() }

    /** The finger is here, from 0 to 1. Playback goes there with [finish], and until then on as before. */
    public fun scrub(fraction: Float) {
        finger = fraction.coerceIn(0f, 1f)
        isScrubbing = true
    }

    /** The finger is gone, and playback goes to its place. */
    public fun finish() {
        if (!isScrubbing) return
        player.seekTo(player.progress().positionAt(finger))
        end()
    }

    /** The finger is gone, and nothing happens. */
    public fun cancel() {
        if (isScrubbing) end()
    }

    /**
     * The place as the controls write it, for example 4:05: from the start of what one can see, or back from now in a
     * live stream. Read it as low down as [time].
     *
     * @param context has the language of your texts, and with it the digits
     */
    public fun timeText(context: Context): String =
        formatPlaybackTime(context, behindLive?.unaryMinus() ?: (time - range.start))

    /** Goes to one of the [spokenSteps]. */
    internal fun seekToStep(step: Int) = player.seekTo(player.progress().range.start + SpokenStep * step)

    internal fun seekBy(offset: Duration) = player.seekBy(offset)

    internal fun togglePlay() = player.togglePlay()

    private fun end() {
        progress = player.progress() // before the bar looks at it, or it would jump back for a moment
        isScrubbing = false
    }

    private fun watch() {
        val _ = moment // whoever reads it draws again
        isWatched.value = true
    }

    /** Follows the player until it is cancelled. [rememberTimelineState] does it for you. */
    public suspend fun follow(): Nothing = coroutineScope {
        launch { player.state.collect { state = it } }
        launch { player.progress(every = 1.seconds).collect { progress = it } }
        launch { moveBar() }
        // The finger and not the place, because that of a live stream moves on under a finger that rests.
        launch { previews.follow(snapshotFlow { if (isScrubbing) finger else null }) }
        awaitCancellation()
    }

    /** Draws bars again whenever they have changed a little. The more often the shorter the media is. */
    private suspend fun moveBar(): Unit = player.state.collectLatest { state ->
        moment++
        while (true) {
            val _ = isWatched.first { it }
            isWatched.value = false
            val step = if (state.isPlaying && start != null) length / Steps / state.speed.toDouble() else 1.seconds
            delay(step.coerceIn(ShortestStep, 1.seconds))
            // Nothing else tells that a paused film goes on loading, or that a live stream moves away from the viewer.
            if (!state.isPlaying || start == null) progress = player.progress()
            moment++
        }
    }

    internal companion object {
        /** As far as one swipe with TalkBack goes. */
        val SpokenStep = 10.seconds

        /** A viewer does not notice a delay as short as this. */
        private val CloseToLive = 5.seconds

        /** Streams without a way back still say that they have a few pieces. */
        private val ShortestLiveRange = 1.minutes

        /** A bar moves in so many steps, which is about a pixel on most screens. */
        private const val Steps = 2000

        /** One picture of the screen. */
        private val ShortestStep = 16.milliseconds
    }
}

/** Follows [player] while the app is on the screen. */
@Composable
public fun rememberTimelineState(player: XvpPlayer): TimelineState {
    val state = remember(player) { TimelineState(player) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(state, lifecycle) { lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { state.follow() } }
    return state
}

private fun Duration.floor(): Duration = if (isInfinite()) this else inWholeSeconds.seconds
