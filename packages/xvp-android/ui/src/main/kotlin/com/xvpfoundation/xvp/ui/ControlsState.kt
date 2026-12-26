@file:JvmName("ControlsStateKt")

package com.xvpfoundation.xvp.ui

import android.view.accessibility.AccessibilityManager
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.annotation.RememberInComposition
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalContext
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * Whether the controls are there. They go by themselves while the video plays and nobody touches them.
 *
 * @param hideAfter how long they stay then. It is longer for viewers who asked Android for more time, and for ever for
 *   those who hear the screen
 */
@Stable
public class ControlsState
@RememberInComposition
constructor(private val player: XvpPlayer, private val hideAfter: Duration = 3.seconds) {
    /** Whether the controls are there now. True at first. */
    public var isVisible: Boolean by mutableStateOf(true)
        private set

    /** @property touches counts up, so that the time begins again. */
    private data class Attention(val touches: Int = 0, val holds: Int = 0)

    private val attention = MutableStateFlow(Attention())

    /** What Android makes of the time. Infinite if they have to stay. */
    internal var recommended: (Duration) -> Duration = { it }

    /** Shows the controls. The time after which they go begins again. */
    public fun show() {
        isVisible = true
        attention.update { it.copy(touches = it.touches + 1) }
    }

    /** Hides the controls at once, also while nothing plays. */
    public fun hide() {
        isVisible = false
    }

    /** What a tap on the picture does. While the viewer has to do something, there is something to do it with. */
    internal fun toggle() {
        if (!isVisible) {
            show()
        } else if (canHide) {
            hide()
        }
    }

    /** Somebody uses the controls that are there, so that the time begins again. */
    internal fun stay() {
        if (isVisible) show()
    }

    /** The mouse goes to something else. */
    internal fun leave() {
        if (player.state.value.isPlaying) hide()
    }

    internal val canHide: Boolean
        get() =
            when (player.state.value.status) {
                PlaybackStatus.Idle,
                PlaybackStatus.Loading,
                PlaybackStatus.Ended,
                is PlaybackStatus.Failed -> false
                else -> recommended(hideAfter).isFinite()
            }

    /** Keeps them there until it is cancelled. Call it in a `LaunchedEffect` inside of an open menu. */
    public suspend fun hold(): Nothing {
        isVisible = true
        attention.update { it.copy(holds = it.holds + 1) }
        try {
            awaitCancellation()
        } finally {
            attention.update { it.copy(touches = it.touches + 1, holds = it.holds - 1) }
        }
    }

    /** Follows the player until it is cancelled. [rememberControlsState] does it for you. */
    public suspend fun follow(): Nothing = coroutineScope {
        launch { player.state.map(::Reason).distinctUntilChanged().drop(1).collect { if (it.asksForControls) show() } }
        launch {
            // For sound alone there is no picture to look at.
            val isWatched = player.state.map { it.isPlaying && it.videoSize != null }.distinctUntilChanged()
            combine(isWatched, attention, ::Pair).collectLatest { (isWatched, attention) ->
                val time = recommended(hideAfter)
                if (!isWatched || attention.holds > 0 || time.isInfinite()) return@collectLatest
                delay(time)
                isVisible = false
            }
        }
        awaitCancellation()
    }

    /** What makes controls come by themselves. */
    private data class Reason(val item: String?, val waitsForViewer: Boolean, val ad: String?, val canSkip: Boolean) {
        constructor(
            state: PlayerState
        ) : this(state.media?.id, !state.canPause, state.ad?.id, state.ad?.canSkip == true)

        val asksForControls: Boolean
            get() = waitsForViewer || ad != null
    }
}

/** Follows [player] for as long as it is a part of the composition. */
@Composable
public fun rememberControlsState(player: XvpPlayer, hideAfter: Duration = 3.seconds): ControlsState {
    val state = remember(player, hideAfter) { ControlsState(player, hideAfter) }
    val forTime = LocalAccessibilityManager.current
    val context = LocalContext.current
    // There is no such service in a preview.
    val forTouch: AccessibilityManager? =
        remember(context) { context.getSystemService(AccessibilityManager::class.java) }
    SideEffect {
        state.recommended = { time ->
            val millis =
                forTime?.calculateRecommendedTimeoutMillis(
                    originalTimeoutMillis = time.inWholeMilliseconds,
                    containsIcons = true,
                    containsText = true,
                    containsControls = true,
                )
            when {
                // Who hears the screen goes from one button to the next, and nothing may vanish on the way.
                forTouch?.isTouchExplorationEnabled == true || millis == Long.MAX_VALUE -> Duration.INFINITE
                else -> millis?.milliseconds ?: time
            }
        }
    }
    LaunchedEffect(state) { state.follow() }
    return state
}
