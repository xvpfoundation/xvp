package com.xvpfoundation.xvp.ui

import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.toRect
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import com.xvpfoundation.xvp.VideoSize
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Fills the room that there is. A side that the parent leaves open follows from the shape of the video, which is 16 to
 * 9 until it is known.
 */
internal fun Modifier.videoShape(video: () -> VideoSize?): Modifier = layout { measurable, constraints ->
    val size = constraints.sizeFor(video()?.aspectRatio ?: UsualRatio, unlimited = UnlimitedWidth.roundToPx())
    val placeable = measurable.measure(Constraints.fixed(size.width, size.height))
    layout(size.width, size.height) { placeable.place(0, 0) }
}

/** @param unlimited the width if the parent sets no limit at all */
private fun Constraints.sizeFor(ratio: Float, unlimited: Int): IntSize {
    val width =
        when {
            hasFixedWidth || hasBoundedWidth && !hasBoundedHeight -> maxWidth
            hasBoundedHeight -> min(maxWidth.toFloat(), maxHeight * ratio).roundToInt()
            else -> unlimited
        }.coerceIn(minWidth, maxWidth)
    val height = if (hasFixedHeight) maxHeight else (width / ratio).roundToInt().coerceIn(minHeight, maxHeight)
    return IntSize(width, height)
}

/** Lays out all of the video, also what is outside of the place that it has. */
internal fun Modifier.picture(video: () -> VideoSize?, contentScale: ContentScale): Modifier =
    layout { measurable, constraints ->
        val all = IntSize(constraints.maxWidth, constraints.maxHeight)
        val place = pictureIn(all.toSize(), video(), contentScale)
        val placeable =
            measurable.measure(Constraints.fixed(place.width.roundToInt(), place.height.roundToInt()))
        layout(all.width, all.height) {
            placeable.place(IntOffset((all.width - placeable.width) / 2, (all.height - placeable.height) / 2))
        }
    }

/** Where all of the video is in a place of [size]. A part of it can be outside. */
internal fun pictureIn(size: Size, video: VideoSize?, contentScale: ContentScale): Rect {
    if (video == null || size.isEmpty()) return size.toRect()
    val source = Size(video.width.toFloat(), video.height.toFloat())
    val factor = contentScale.computeScaleFactor(source, size)
    val picture = Size(source.width * factor.scaleX, source.height * factor.scaleY)
    return Rect(Offset((size.width - picture.width) / 2, (size.height - picture.height) / 2), picture)
}

private const val UsualRatio = 16f / 9
private val UnlimitedWidth = 320.dp
