package com.xvpfoundation.xvp.ui

import android.os.Build
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.node.CompositionLocalConsumerModifierNode
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.GlobalPositionAwareModifierNode
import androidx.compose.ui.node.LayoutAwareModifierNode
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.TraversableNode
import androidx.compose.ui.node.currentValueOf
import androidx.compose.ui.node.findNearestAncestor
import androidx.compose.ui.node.requireView
import androidx.compose.ui.platform.InspectorInfo
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.toSize

/**
 * What the parts of a [VideoPlayer] know about each other. An app fills its slots, so nobody can hand it to them. They
 * look for it above themselves.
 */
@Stable
internal class VideoFrame {
    var contentScale: ContentScale by mutableStateOf(ContentScale.Fit)
    var size: Size by mutableStateOf(Size.Zero)

    /** Whether the viewer wants no black bars, see [pinchToFill]. */
    var isFilled: Boolean by mutableStateOf(false)

    /** Where things are in here. Not a state: whoever asks for a place has just been placed. */
    var coordinates: LayoutCoordinates? = null

    /** The places of what lies on the picture, by who put it there. Subtitles make room for it. */
    val covered = mutableStateMapOf<Any, Rect>()

    /** The shade of the controls. It is drawn here, so that subtitles are on top of it. */
    var shade: (DrawScope.() -> Unit)? by mutableStateOf(null)
}

/** Shows this to be the player that has [frame]. */
internal fun Modifier.videoFrame(frame: VideoFrame): Modifier = this then VideoFrameElement(frame)

/** The player around this. Null if an app uses a part of it alone. */
internal fun DelegatableNode.findVideoFrame(): VideoFrame? =
    (findNearestAncestor(VideoFrameKey) as VideoFrameNode?)?.frame

private data object VideoFrameKey

private data class VideoFrameElement(val frame: VideoFrame) : ModifierNodeElement<VideoFrameNode>() {
    override fun create() = VideoFrameNode(frame)

    override fun update(node: VideoFrameNode) {
        node.frame = frame
    }

    override fun InspectorInfo.inspectableProperties() {
        name = "videoFrame"
    }
}

private class VideoFrameNode(var frame: VideoFrame) : Modifier.Node(), TraversableNode, LayoutAwareModifierNode {
    override val traverseKey: Any = VideoFrameKey

    override fun onPlaced(coordinates: LayoutCoordinates) {
        frame.coordinates = coordinates
    }

    override fun onRemeasured(size: IntSize) {
        frame.size = size.toSize()
    }
}

/** Tells subtitles to make room for this, while [isThere]. */
internal fun Modifier.coversVideo(isThere: Boolean = true): Modifier = this then CoversVideoElement(isThere)

private data class CoversVideoElement(val isThere: Boolean) : ModifierNodeElement<CoversVideoNode>() {
    override fun create() = CoversVideoNode(isThere)

    override fun update(node: CoversVideoNode) {
        node.isThere = isThere
        node.tell()
    }

    override fun InspectorInfo.inspectableProperties() {
        name = "coversVideo"
        value = isThere
    }
}

private class CoversVideoNode(var isThere: Boolean) : Modifier.Node(), GlobalPositionAwareModifierNode {
    private var frame: VideoFrame? = null
    private var place: Rect? = null

    override fun onAttach() {
        frame = findVideoFrame()
    }

    override fun onGloballyPositioned(coordinates: LayoutCoordinates) {
        val player = frame?.coordinates?.takeIf { it.isAttached }
        place = player?.localBoundingBoxOf(coordinates, clipBounds = false)?.takeIf { !it.isEmpty }
        tell()
    }

    fun tell() {
        val covered = frame?.covered ?: return
        val place = place.takeIf { isThere }
        // It comes here also when a page scrolls, and then nothing has changed.
        if (covered[this] == place) return
        if (place == null) covered -= this else covered[this] = place
    }

    override fun onDetach() {
        frame?.covered?.remove(this)
        frame = null
        place = null
    }
}

/** Draws [shade] on the whole player and under its subtitles, or here if there is no player around. */
internal fun Modifier.shade(shade: DrawScope.() -> Unit): Modifier = this then ShadeElement(shade)

private data class ShadeElement(val shade: DrawScope.() -> Unit) : ModifierNodeElement<ShadeNode>() {
    override fun create() = ShadeNode(shade)

    override fun update(node: ShadeNode) {
        node.renew(shade)
    }

    override fun InspectorInfo.inspectableProperties() {
        name = "shade"
    }
}

private class ShadeNode(private var shade: DrawScope.() -> Unit) : Modifier.Node(), DrawModifierNode {
    private var frame: VideoFrame? = null

    override fun onAttach() {
        frame = findVideoFrame()
        frame?.shade = shade
    }

    fun renew(shade: DrawScope.() -> Unit) {
        this.shade = shade
        frame?.shade = shade
    }

    override fun ContentDrawScope.draw() {
        if (frame == null) shade()
        drawContent()
    }

    override fun onDetach() {
        frame?.shade = null
        frame = null
    }
}

/** Tells whether the player fills its window. Then the button for the full screen leads back. */
internal fun Modifier.onFullscreen(tell: (Boolean) -> Unit): Modifier = this then FullscreenElement(tell)

private data class FullscreenElement(val tell: (Boolean) -> Unit) : ModifierNodeElement<FullscreenNode>() {
    override fun create() = FullscreenNode(tell)

    override fun update(node: FullscreenNode) {
        node.tell = tell
    }

    override fun InspectorInfo.inspectableProperties() {
        name = "onFullscreen"
    }
}

private class FullscreenNode(var tell: (Boolean) -> Unit) :
    Modifier.Node(), GlobalPositionAwareModifierNode, CompositionLocalConsumerModifierNode {
    override fun onGloballyPositioned(coordinates: LayoutCoordinates) {
        // The controls can be smaller, because an app keeps them away from the bars of the system.
        val player = findVideoFrame()?.coordinates?.takeIf { it.isAttached } ?: coordinates
        tell(player.size == windowSize())
    }

    private fun windowSize(): IntSize {
        if (Build.VERSION.SDK_INT >= 28) return currentValueOf(LocalWindowInfo).containerSize
        // There, Compose asks for it too early when the device turns, and then it keeps the old one.
        val window = requireView().rootView
        return IntSize(window.width, window.height)
    }
}
