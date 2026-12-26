package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.focusable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequesterModifierNode
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.focus.requestFocus
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.platform.InspectorInfo
import androidx.compose.ui.platform.LocalView
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Where keys go. Somebody with a remote control has nothing but the focus, so it must never be on something that has
 * just gone.
 */
@Stable
internal class PlayerFocus {
    /** The player itself. It has the focus while the controls are away. */
    val picture = FocusPlace()

    /** What matters most among the controls: to play and to pause, or the one button that helps after an error. */
    val first = FocusPlace()
    val play = FocusPlace()
    val timeline = FocusPlace()
    val offer = FocusPlace()

    /** The two buttons that open the menu. */
    val settings = FocusPlace()
    val subtitles = FocusPlace()

    var isInside by mutableStateOf(false)
    var isOnPicture by mutableStateOf(false)
    var isOnOffer by mutableStateOf(false)

    /** Whether one of the controls has it, which come and go. */
    val isOnButton: Boolean
        get() = isInside && !isOnPicture && !isOnOffer

    /** Where the last key leads to among the controls: up and down to a button, left and right to the timeline. */
    var wanted: FocusPlace? by mutableStateOf(null)

    /** The button that had it is gone, and now keys would go nowhere. */
    var isLost by mutableStateOf(false)

    /** It is on its way to a place outside of the player. */
    var isLeaving = false

    /** Goes to [place], or to the player if the controls do not have it. */
    suspend fun goTo(place: FocusPlace) {
        val isThere = withTimeoutOrNull(Patience) { place.take() } == true
        if (!isThere) picture.take()
    }

    private companion object {
        /** The controls are only composed when they are laid out, and that can come later. */
        val Patience = 100.milliseconds
    }
}

/** Something that can have the focus, and that comes and goes. */
@Stable
internal class FocusPlace {
    private var node: FocusRequesterModifierNode? by mutableStateOf(null)

    /** Gives it the focus, as soon as it is there. */
    @IgnorableReturnValue
    suspend fun take(): Boolean = snapshotFlow { node }.filterNotNull().first().requestFocus()

    /** Returns false if it is not there. */
    @IgnorableReturnValue
    fun takeNow(): Boolean = node?.requestFocus() == true

    fun come(node: FocusRequesterModifierNode) {
        this.node = node
    }

    fun go(node: FocusRequesterModifierNode) {
        if (this.node === node) this.node = null
    }
}

/** What follows in the chain, or is inside, is [place]. */
internal fun Modifier.focusPlace(place: FocusPlace): Modifier = this then FocusPlaceElement(place)

private data class FocusPlaceElement(val place: FocusPlace) : ModifierNodeElement<FocusPlaceNode>() {
    override fun create() = FocusPlaceNode(place)

    override fun update(node: FocusPlaceNode) {
        node.place.go(node)
        node.place = place
        place.come(node)
    }

    override fun InspectorInfo.inspectableProperties() {
        name = "focusPlace"
    }
}

private class FocusPlaceNode(var place: FocusPlace) : Modifier.Node(), FocusRequesterModifierNode {
    override fun onAttach() = place.come(this)

    override fun onDetach() = place.go(this)
}

/**
 * Makes the player itself a place for the focus, and sees when it comes and goes.
 *
 * @param onEnter it comes from outside of the player
 * @param onLeave nothing in here has it any more
 */
@Composable
internal fun Modifier.focusHome(focus: PlayerFocus, onEnter: () -> Unit, onLeave: () -> Unit): Modifier {
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    return onFocusChanged {
            val wasInside = focus.isInside
            val wasOnButton = wasInside && !focus.isOnPicture
            focus.isInside = it.hasFocus
            focus.isOnPicture = it.isFocused
            if (!wasInside && it.hasFocus && !focus.isLost) onEnter()
            if (it.hasFocus) focus.isLost = false // it came back by itself
            if (wasInside && !it.hasFocus) {
                onLeave()
                if (wasOnButton && !focus.isLeaving && view.hasFocus()) focus.isLost = true
            }
        }
        .focusPlace(focus.picture)
        .focusProperties {
            // Comes when the focus goes to another place, and not when its button is gone.
            onExit = {
                focus.isLeaving = true
                scope.launch { focus.isLeaving = false }
            }
        }
        .focusable()
}

/** Moves the focus along with what comes and goes. */
@Composable
internal fun FocusEffects(
    focus: PlayerFocus,
    isVisible: Boolean,
    offer: Offer?,
    hasError: Boolean,
    isTv: Boolean,
    isFullscreen: Boolean,
) {
    // One press of the button in the middle skips the intro. An ad has nothing else to press.
    val isForOffer = isTv && offer != null && (!isVisible || offer.isForAd)
    val isOnNothing = focus.isLost || focus.isOnPicture || focus.isOnOffer && offer == null
    // On a TV the controls always have it. A keyboard also has keys for the picture itself.
    val isForControls = isTv || focus.wanted != null || focus.isLost
    val isForHelp = isTv && hasError // the button that tries again
    LaunchedEffect(isVisible, isForOffer, isOnNothing, isForControls, isForHelp) {
        val place = focus.wanted ?: focus.first
        // As long as one can see the button that has it, the next key is for that button.
        if (!isVisible) withTimeoutOrNull(GoMillis.milliseconds) { snapshotFlow { focus.isOnButton }.first { !it } }
        when {
            !focus.isInside && !focus.isLost -> Unit // it is somewhere else in the app
            isForOffer -> focus.offer.take()
            !isVisible -> focus.picture.take()
            isForControls && (isOnNothing || focus.wanted != null || isForHelp) -> focus.goTo(place)
        }
        focus.isLost = false
        focus.wanted = null
        // A slow device shows them later than one can wait for, and then nothing would tell the viewer where one is.
        if (isTv && isVisible && focus.isOnPicture) place.take()
    }
    val isAlone = isTv && isFullscreen
    LaunchedEffect(isAlone) { if (isAlone) focus.picture.take() }
}

/** Gives the focus back to the button that has opened the menu. */
@Composable
internal fun RestoredFocus(opener: FocusPlace, focus: PlayerFocus) {
    DisposableEffect(opener) {
        onDispose {
            val isInMenu = focus.isInside && !focus.isOnPicture
            if (isInMenu && !opener.takeNow()) focus.isLost = true
        }
    }
}
