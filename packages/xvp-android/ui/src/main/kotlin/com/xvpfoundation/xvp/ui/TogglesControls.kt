@file:JvmName("TogglesControlsKt")

package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.KeyInputModifierNode
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.SuspendingPointerInputModifierNode
import androidx.compose.ui.node.CompositionLocalConsumerModifierNode
import androidx.compose.ui.node.DelegatingNode
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.ObserverModifierNode
import androidx.compose.ui.node.SemanticsModifierNode
import androidx.compose.ui.node.currentValueOf
import androidx.compose.ui.node.invalidateSemantics
import androidx.compose.ui.node.observeReads
import androidx.compose.ui.platform.InspectorInfo
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

/**
 * Brings controls of your own and sends them away. [PlayerControls] does it by itself.
 *
 * Put it on what fills the player and has your controls inside. A tap beside your buttons shows or hides them, and they
 * stay while somebody touches them, moves a mouse or presses a key. A screen reader finds a button for them here. For a
 * TV add `focusable()`: then a key brings them, too.
 */
public fun Modifier.togglesControls(state: ControlsState): Modifier = this then TogglesControlsElement(state)

private data class TogglesControlsElement(val state: ControlsState) : ModifierNodeElement<TogglesControlsNode>() {
    override fun create() = TogglesControlsNode(state)

    override fun update(node: TogglesControlsNode) = node.update(state)

    override fun InspectorInfo.inspectableProperties() {
        name = "togglesControls"
        properties["state"] = state
    }
}

private class TogglesControlsNode(private var state: ControlsState) :
    DelegatingNode(),
    SemanticsModifierNode,
    KeyInputModifierNode,
    CompositionLocalConsumerModifierNode,
    ObserverModifierNode {

    private val pointers = delegate(SuspendingPointerInputModifierNode { follow() })

    fun update(new: ControlsState) {
        if (state === new) return
        state = new
        pointers.resetPointerInputHandler()
        onObservedReadsChanged()
    }

    override fun onAttach() = onObservedReadsChanged()

    override fun onObservedReadsChanged() {
        observeReads { val _ = state.isVisible }
        invalidateSemantics()
    }

    override fun SemanticsPropertyReceiver.applySemantics() {
        val name = if (state.isVisible) R.string.xvp_hide_controls else R.string.xvp_show_controls
        contentDescription = currentValueOf(LocalContext).getString(name)
        role = Role.Button
        onClick {
            state.toggle()
            true
        }
    }

    private suspend fun PointerInputScope.follow() = coroutineScope {
        launch { watch(state) }
        awaitEachGesture {
            val down = awaitFirstDown()
            val up = waitForUpOrCancellation()
            // They are there for as long as a mouse moves, so its button has nothing to do with them.
            if (up == null || down.type == PointerType.Mouse) return@awaitEachGesture
            up.consume()
            state.toggle()
        }
    }

    override fun onPreKeyEvent(event: KeyEvent): Boolean {
        state.stay()
        return false
    }

    override fun onKeyEvent(event: KeyEvent): Boolean {
        if (state.isVisible || event.type != KeyEventType.KeyDown || event.key !in ButtonKeys) return false
        state.show()
        return true
    }
}

/** Keeps [controls] while somebody uses them. It sees everything first, also what buttons take, and takes nothing. */
internal suspend fun PointerInputScope.watch(controls: ControlsState) {
    awaitPointerEventScope {
        var place = Offset.Unspecified // `positionChanged` is always false for a mouse without a pressed button
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            val pointer = event.changes.first()
            val hasMoved = pointer.position != place // it also hears of a mouse that rests, when the layout changes
            place = pointer.position
            when {
                pointer.type != PointerType.Mouse -> controls.stay()
                event.type == PointerEventType.Move && hasMoved -> controls.show()
                event.type == PointerEventType.Exit -> controls.leave()
            }
        }
    }
}
