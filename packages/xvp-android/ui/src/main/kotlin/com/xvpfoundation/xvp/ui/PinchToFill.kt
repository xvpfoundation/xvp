package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.State
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.SuspendingPointerInputModifierNode
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.ScaleFactor
import androidx.compose.ui.layout.lerp
import androidx.compose.ui.node.CompositionLocalConsumerModifierNode
import androidx.compose.ui.node.DelegatingNode
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.currentValueOf
import androidx.compose.ui.platform.InspectorInfo
import androidx.compose.ui.platform.LocalHapticFeedback

/** Two fingers that part fill the player with the picture. When they meet again, all of it is back. */
internal fun Modifier.pinchToFill(isOn: Boolean): Modifier = this then PinchElement(isOn)

private data class PinchElement(val isOn: Boolean) : ModifierNodeElement<PinchNode>() {
    override fun create() = PinchNode(isOn)

    override fun update(node: PinchNode) {
        node.isOn = isOn
        if (!isOn) node.fill(false)
    }

    override fun InspectorInfo.inspectableProperties() {
        name = "pinchToFill"
        value = isOn
    }
}

private class PinchNode(var isOn: Boolean) : DelegatingNode(), CompositionLocalConsumerModifierNode {
    private var frame: VideoFrame? = null

    init {
        delegate(SuspendingPointerInputModifierNode { awaitEachGesture { followFingers() } })
    }

    override fun onAttach() {
        frame = findVideoFrame()
    }

    override fun onDetach() {
        fill(false) // the small window shows all of the picture
        frame = null
    }

    fun fill(isFilled: Boolean) {
        frame?.isFilled = isFilled
    }

    private suspend fun AwaitPointerEventScope.followFingers() {
        val _ = awaitFirstDown(requireUnconsumed = false)
        var start = 0f // how far apart they were
        do {
            val event = awaitPointerEvent()
            val fingers = event.changes.filter { it.pressed }
            if (!isOn || fingers.size != 2) {
                start = 0f
                continue
            }
            event.changes.forEach { it.consume() } // or the first one would be a tap or a swipe
            val distance = (fingers[0].position - fingers[1].position).getDistance()
            if (start == 0f) start = distance
            val isWider = distance > start * Clear
            if (!isWider && distance >= start / Clear) continue
            start = distance // from here they can also go back
            if (frame?.isFilled == isWider) continue
            fill(isWider)
            currentValueOf(LocalHapticFeedback).performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
        } while (event.changes.any { it.pressed })
    }

    private companion object {
        /** So much further apart or closer together is meant. */
        const val Clear = 1.2f
    }
}

/** From what the app wants to a picture without black bars. [part] says how far, and moves without composing. */
internal class FillingScale(private val usual: ContentScale, private val part: State<Float>) : ContentScale {
    override fun computeScaleFactor(srcSize: Size, dstSize: Size): ScaleFactor {
        val scale = usual.computeScaleFactor(srcSize, dstSize)
        val part = part.value
        return if (part == 0f) scale else lerp(scale, ContentScale.Crop.computeScaleFactor(srcSize, dstSize), part)
    }
}
