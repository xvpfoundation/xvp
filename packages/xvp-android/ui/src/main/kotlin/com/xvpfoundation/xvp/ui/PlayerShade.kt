package com.xvpfoundation.xvp.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp

/** Darkens the picture under the controls: all of it a little, and more at the edges, where one has to read. */
@Composable
internal fun Shade(
    isVisible: Boolean,
    colors: PlayerColors,
    size: ControlsSize,
    margins: Margins,
    modifier: Modifier = Modifier,
) {
    val strength =
        animateFloatAsState(
            targetValue = if (isVisible) 1f else 0f,
            animationSpec = if (isVisible) tween(ComeMillis) else tween(GoMillis, easing = Going),
        )
    val density = LocalDensity.current
    val shade =
        remember(colors.scrim, size, density, margins) {
            // On a TV everything is at the bottom, also the title. The picture above stays as it is.
            val isTv = size == ControlsSize.Tv
            val heights = with(density) { if (isTv) 0f to 340.dp.toPx() else 96.dp.toPx() to 140.dp.toPx() }
            PlayerShade(colors.scrim, !isTv, heights.first, heights.second, margins, strength)
        }
    Spacer(modifier.shade(shade::draw))
}

private class PlayerShade(
    private val color: Color,
    private val isEverywhere: Boolean,
    private val top: Float,
    private val bottom: Float,
    private val margins: Margins,
    private val strength: State<Float>,
) {
    // They keep their shaders, so they are made once and not for each picture.
    private val falling =
        Brush.verticalGradient(0f to color, 0.5f to color.part(0.4f), 1f to color.part(0f), endY = maxOf(top, 1f))

    // Where the rest of the picture stays as it is, the edge alone has to do it, also in the snow.
    private val rising = run {
        val (middle, end) = if (isEverywhere) 0.4f to 1f else 1.2f to 1.7f
        Brush.verticalGradient(0f to color.part(0f), 0.5f to color.part(middle), 1f to color.part(end), endY = bottom)
    }

    fun draw(scope: DrawScope): Unit = with(scope) {
        val strength = strength.value
        if (strength == 0f) return
        if (isEverywhere) drawRect(color, alpha = strength)
        // Under the bars of the system it is as dark as at the edge, and it ends as far from the words as without them.
        val (_, above, _, below) = margins.sides
        if (top > 0) {
            if (above > 0) drawRect(color, size = Size(size.width, above.toFloat()), alpha = strength)
            translate(top = above.toFloat()) { drawRect(falling, size = Size(size.width, top), alpha = strength) }
        }
        val end = size.height - below
        if (below > 0) drawRect(color, Offset(0f, end), Size(size.width, below.toFloat()), alpha = strength)
        translate(top = end - bottom) { drawRect(rising, size = Size(size.width, bottom), alpha = strength) }
    }
}

/** The color with [part] of its alpha, or with more than all of it. */
internal fun Color.part(part: Float): Color = copy(alpha = (alpha * part).coerceAtMost(1f))
