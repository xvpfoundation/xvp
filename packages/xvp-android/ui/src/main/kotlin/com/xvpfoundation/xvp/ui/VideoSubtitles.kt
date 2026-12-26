@file:OptIn(InternalXvpApi::class)
@file:JvmName("VideoSubtitlesKt")

package com.xvpfoundation.xvp.ui

import android.graphics.RectF
import android.view.accessibility.CaptioningManager
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.CacheDrawModifierNode
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.node.DelegatingNode
import androidx.compose.ui.node.LayoutAwareModifierNode
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.SemanticsModifierNode
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.platform.InspectorInfo
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import com.xvpfoundation.xvp.Cue
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.SubtitlePainter
import com.xvpfoundation.xvp.SubtitleStyle
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.VideoSize
import com.xvpfoundation.xvp.XvpPlayer
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * Draws [XvpPlayer.cues] where they want to be, inside the picture and without covering each other. Each line runs in
 * the direction of its own text, also in an app of the other direction.
 */
@Composable
public fun VideoSubtitles(
    player: XvpPlayer,
    modifier: Modifier = Modifier,
    style: SubtitleStyle = rememberSubtitleStyle(),
) {
    Box(modifier then SubtitlesElement(player, style))
}

/** What the viewer chose in the caption settings of the device. It follows when they change. */
@Composable
public fun rememberSubtitleStyle(): SubtitleStyle {
    val context = LocalContext.current
    var style by remember(context) { mutableStateOf(SubtitleStyle.system(context)) }
    DisposableEffect(context) {
        // There is no such service in a preview.
        val settings: CaptioningManager? = context.getSystemService(CaptioningManager::class.java)
        val listener =
            object : CaptioningManager.CaptioningChangeListener() {
                override fun onEnabledChanged(enabled: Boolean) = read()

                override fun onFontScaleChanged(fontScale: Float) = read()

                override fun onUserStyleChanged(userStyle: CaptioningManager.CaptionStyle) = read()

                private fun read() {
                    style = SubtitleStyle.system(context)
                }
            }
        settings?.addCaptioningChangeListener(listener)
        onDispose { settings?.removeCaptioningChangeListener(listener) }
    }
    return style
}

private data class SubtitlesElement(val player: XvpPlayer, val style: SubtitleStyle) :
    ModifierNodeElement<SubtitlesNode>() {
    override fun create() = SubtitlesNode(player, style)

    override fun update(node: SubtitlesNode) {
        node.style = style
        node.renew(player)
    }

    override fun InspectorInfo.inspectableProperties() {
        name = "subtitles"
        properties["style"] = style
    }
}

/** Reads the cues itself, so that nothing has to be composed when somebody speaks. */
private class SubtitlesNode(private var player: XvpPlayer, style: SubtitleStyle) :
    DelegatingNode(), LayoutAwareModifierNode, SemanticsModifierNode {

    var style: SubtitleStyle by mutableStateOf(style)
    private var cues: List<Cue> by mutableStateOf(emptyList())
    private var tracks: Tracks by mutableStateOf(Tracks())
    private var video: VideoSize? by mutableStateOf(null)

    private var frame: VideoFrame? = null

    /** Where this is in the [frame]. */
    private var place: Offset by mutableStateOf(Offset.Zero)
    private var following: Job? = null

    private val painter = SubtitlePainter()
    private var moved = 1f
    private var moving: Job? = null

    private val drawing =
        delegate(
            CacheDrawModifierNode {
                // All states that are read here lay the text out again when they change.
                layOut(size, density)
                onDrawBehind { drawIntoCanvas { painter.draw(it.nativeCanvas, moved) } }
            }
        )

    override fun onAttach() {
        frame = findVideoFrame()
        follow()
    }

    override fun onDetach() {
        frame = null
    }

    fun renew(player: XvpPlayer) {
        if (player === this.player) return
        this.player = player
        if (isAttached) follow()
    }

    private fun follow() {
        following?.cancel()
        // At once, because a preview has no second frame.
        cues = player.cues.value
        tracks = player.state.value.tracks
        video = player.state.value.videoSize
        following =
            coroutineScope.launch {
                launch { player.cues.collect { cues = it } }
                player.state.collect {
                    tracks = it.tracks
                    video = it.videoSize
                }
            }
    }

    override fun onPlaced(coordinates: LayoutCoordinates) {
        val around = frame?.coordinates?.takeIf { it.isAttached } ?: return
        place = around.localPositionOf(coordinates, Offset.Zero)
    }

    private fun layOut(size: Size, density: Float) {
        val frame = frame
        val picture =
            if (frame == null) pictureIn(size, video, ContentScale.Fit)
            else pictureIn(frame.size, video, frame.contentScale).translate(-place)
        val hasToMove =
            painter.layOut(
                cues = cues,
                tracks = tracks,
                style = style,
                picture = picture.run { RectF(left, top, right, bottom) },
                width = size.width,
                height = size.height,
                controls =
                    frame?.covered?.values.orEmpty().map {
                        RectF(it.left - place.x, it.top - place.y, it.right - place.x, it.bottom - place.y)
                    },
                density = density,
            )
        if (hasToMove) move()
    }

    private fun move() {
        moving?.cancel()
        moved = 0f
        moving =
            coroutineScope.launch {
                animate(0f, 1f, animationSpec = tween(MoveMillis)) { value, _ ->
                    moved = value
                    drawing.invalidateDraw()
                }
            }
    }

    override fun SemanticsPropertyReceiver.applySemantics() {
        // To be found, not to be spoken by itself. It would talk over the film.
        val words = cues.joinToString("\n") { it.text }
        if (words.isNotBlank()) text = AnnotatedString(words)
    }

    private companion object {
        /** As long as it takes the controls to come or to go. */
        const val MoveMillis = 250
    }
}
