package com.xvpfoundation.xvp.ui

import android.content.res.Configuration
import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToDownIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.PointerInputModifierNode
import androidx.compose.ui.platform.InspectorInfo
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntSize
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.time.Duration
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

@Composable
internal fun isTv(): Boolean =
    LocalConfiguration.current.uiMode and Configuration.UI_MODE_TYPE_MASK == Configuration.UI_MODE_TYPE_TELEVISION

/** What a screen reader finds on the picture: a button for the controls, and the gestures as actions. */
@Composable
internal fun Modifier.spokenControls(
    player: XvpPlayer,
    controls: ControlsState,
    timeline: TimelineState,
    input: PlayerInput,
): Modifier {
    val show = stringResource(R.string.xvp_show_controls)
    val hide = stringResource(R.string.xvp_hide_controls)
    val step = input.seekStep
    val seconds = step.inWholeSeconds.toInt()
    val back = pluralStringResource(R.plurals.xvp_seek_back, seconds, seconds)
    val forward = pluralStringResource(R.plurals.xvp_seek_forward, seconds, seconds)
    fun seek(label: String, offset: Duration) =
        CustomAccessibilityAction(label) {
            player.seekBy(offset)
            true
        }
    return semantics {
        role = Role.Button
        contentDescription = if (controls.isVisible) hide else show
        onClick {
            if (controls.isVisible) controls.hide() else controls.show()
            true
        }
        if (timeline.canScrub && step > Duration.ZERO) customActions = listOf(seek(back, -step), seek(forward, step))
    }
}

/**
 * Tells when a button in here takes a finger.
 *
 * Controls that go can still be seen for a moment, and somebody whose finger is on its way does not see that they go.
 * So their buttons work until they are gone, and a press brings all of them back: without that, the button would be
 * gone before the finger leaves it, and nothing would happen.
 */
internal fun Modifier.onPress(tell: () -> Unit): Modifier = this then OnPressElement(tell)

private data class OnPressElement(val tell: () -> Unit) : ModifierNodeElement<OnPressNode>() {
    override fun create() = OnPressNode(tell)

    override fun update(node: OnPressNode) {
        node.tell = tell
    }

    override fun InspectorInfo.inspectableProperties() {
        name = "onPress"
    }
}

private class OnPressNode(var tell: () -> Unit) : Modifier.Node(), PointerInputModifierNode {
    override fun onPointerEvent(pointerEvent: PointerEvent, pass: PointerEventPass, bounds: IntSize) {
        // In the last pass it is clear whether a button has taken it.
        if (pass != PointerEventPass.Final) return
        if (pointerEvent.changes.any { it.changedToDownIgnoreConsumed() && it.isConsumed }) tell()
    }

    override fun onCancelPointerInput() = Unit
}

@Composable
internal fun Modifier.playerKeys(
    player: XvpPlayer,
    controls: ControlsState,
    timeline: TimelineState,
    input: PlayerInput,
    feedback: Feedback,
    focus: PlayerFocus,
    isTv: Boolean,
    onFullscreenClick: (() -> Unit)?,
): Modifier {
    val currentFullscreenClick by rememberUpdatedState(onFullscreenClick)
    val keys =
        remember(player, controls, timeline, input, feedback, focus, isTv) {
            PlayerKeys(
                player = player,
                controls = controls,
                timeline = timeline,
                input = input,
                feedback = feedback,
                isTv = isTv,
                onFullscreen = { currentFullscreenClick },
                enterControls = {
                    controls.show()
                    focus.wanted = focus.first
                },
                enterTimeline = {
                    controls.show()
                    focus.wanted = focus.timeline
                },
            )
        }
    return onPreviewKeyEvent {
            // This sees also what a button takes. One that has the focus can be seen, also if the controls are going.
            if (focus.isOnButton && it.key in ButtonKeys) controls.show() else controls.stay()
            false
        }
        .onKeyEvent {
            // While the controls are away, the button of an offer can have the focus. It takes only what is for it.
            keys.onKey(it, isOnPicture = focus.isOnPicture || !controls.isVisible)
        }
}

/** Those that press a button, or go from one to the next. */
internal val ButtonKeys =
    setOf(
        Key.DirectionCenter,
        Key.Enter,
        Key.NumPadEnter,
        Key.Spacebar,
        Key.DirectionUp,
        Key.DirectionDown,
        Key.DirectionLeft,
        Key.DirectionRight,
        Key.Tab,
    )

@Composable
internal fun Modifier.playerGestures(
    player: XvpPlayer,
    controls: ControlsState,
    timeline: TimelineState,
    input: PlayerInput,
    feedback: Feedback,
    focus: PlayerFocus,
    isFullscreen: Boolean,
    onFullscreenClick: (() -> Unit)?,
): Modifier {
    val haptics = LocalHapticFeedback.current
    val context = LocalContext.current
    val window = LocalActivity.current?.window
    val levels = remember(context, window) { DeviceLevels(context, window) }
    if (input.swipes) DisposableEffect(levels) { onDispose { levels.resetBrightness() } }
    val hasKeyboard = LocalConfiguration.current.keyboard == Configuration.KEYBOARD_QWERTY
    val currentFullscreenClick by rememberUpdatedState(onFullscreenClick)
    val currentHasKeyboard by rememberUpdatedState(hasKeyboard)
    val currentIsFullscreen by rememberUpdatedState(isFullscreen)
    val gestures =
        remember(player, controls, timeline, input, feedback, levels, haptics) {
            PlayerGestures(
                player = player,
                controls = controls,
                timeline = timeline,
                input = input,
                feedback = feedback,
                levels = levels,
                haptics = haptics,
                onTap = { if (currentHasKeyboard) focus.picture.takeNow() }, // its keys are for the player now
                onDoubleClick = { currentFullscreenClick?.invoke() },
                leave = { currentFullscreenClick.takeIf { currentIsFullscreen } },
            )
        }
    return pointerInput(gestures) {
        coroutineScope {
            launch { watch(controls) }
            gestures.follow(this@pointerInput)
        }
    }
}
