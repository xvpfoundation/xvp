package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlin.time.Duration

/** What is at the place under the finger: a small picture, the chapter and the time. It goes with the finger. */
@Composable
internal fun ScrubPreview(
    timeline: TimelineState,
    colors: PlayerColors,
    size: ControlsSize,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier.follow({ timeline.fraction }, size.side),
        verticalArrangement = Arrangement.spacedBy(4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        val picture = timeline.preview
        if (picture != null && size.preview > 0.dp) {
            val ratio = picture.width / picture.height.toFloat()
            Image(
                bitmap = picture,
                contentDescription = null, // nobody scrubs with a finger and hears the screen
                modifier =
                    Modifier.sizeIn(maxWidth = size.preview, maxHeight = size.preview * 9 / 16)
                        .aspectRatio(ratio, matchHeightConstraintsFirst = ratio < 16f / 9)
                        .clip(PictureShape)
                        .border(1.dp, colors.content.copy(alpha = 0.35f), PictureShape),
            )
        }
        timeline.chapter?.let {
            PlayerText(it.title, colors.content, size.text, Modifier.widthIn(max = 240.dp), hasShadow = true)
        }
        Position(timeline, colors, size)
    }
}

/** Reads the time itself, so that nothing else is composed when it changes. */
@Composable
private fun Position(timeline: TimelineState, colors: PlayerColors, size: ControlsSize) {
    val isNow = timeline.behindLive == Duration.ZERO
    val text = if (isNow) stringResource(R.string.xvp_live) else timeline.timeText(LocalContext.current)
    PlayerText(text, colors.content, size.title, weight = FontWeight.Bold, hasShadow = true)
}

/** Puts the middle over a place of the timeline, but never over the edge of the player. */
private fun Modifier.follow(fraction: () -> Float, side: Dp): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints.copy(minWidth = 0, minHeight = 0))
    val width = constraints.maxWidth
    layout(width, placeable.height) {
        val middle = side.toPx() + (width - 2 * side.toPx()) * fraction()
        val margin = 8.dp.roundToPx()
        val last = (width - placeable.width - margin).coerceAtLeast(margin)
        placeable.place((middle - placeable.width / 2).roundToInt().coerceIn(margin, last), 0)
    }
}

private val PictureShape = RoundedCornerShape(8.dp)
