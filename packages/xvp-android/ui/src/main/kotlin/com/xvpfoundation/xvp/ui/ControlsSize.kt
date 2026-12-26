package com.xvpfoundation.xvp.ui

import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * How large the controls are. That follows from the room that they get, because a player can be small on a large
 * screen.
 *
 * @property side the margin at the left and at the right
 * @property edge the margin at the top and at the bottom
 * @property play the button in the middle
 * @property seek the buttons beside it
 * @property gap between these
 * @property preview how wide the small picture over the timeline is
 * @property previewEdge how far that is from the bottom
 * @property bar the height of timeline and buttons, with the margin under them
 */
internal enum class ControlsSize(
    val side: Dp,
    val edge: Dp,
    val play: Dp,
    val seek: Dp,
    val gap: Dp,
    val title: TextUnit,
    val text: TextUnit,
    val preview: Dp,
    val previewEdge: Dp,
    val bar: Dp,
) {
    /** One cell of a grid. It has room for one button and the timeline. */
    Tiny(
        side = 12.dp,
        edge = 0.dp,
        play = 48.dp,
        seek = 0.dp,
        gap = 0.dp,
        title = 13.sp,
        text = 12.sp,
        preview = 0.dp,
        previewEdge = 40.dp,
        bar = 48.dp,
    ),

    /** A phone that is held upright. */
    Small(
        side = 16.dp,
        edge = 0.dp,
        play = 64.dp,
        seek = 52.dp,
        gap = 28.dp,
        title = 15.sp,
        text = 13.sp,
        preview = 144.dp,
        previewEdge = 44.dp,
        bar = 84.dp,
    ),

    /** The full screen of a phone, a tablet or a window. */
    Large(
        side = 24.dp,
        edge = 8.dp,
        play = 80.dp,
        seek = 60.dp,
        gap = 52.dp,
        title = 18.sp,
        text = 14.sp,
        preview = 192.dp,
        previewEdge = 52.dp,
        bar = 92.dp,
    ),

    /** Seen from the sofa. The margins are what TVs may cut off. */
    Tv(
        side = 48.dp,
        edge = 27.dp,
        play = 56.dp,
        seek = 56.dp,
        gap = 16.dp,
        title = 28.sp,
        text = 18.sp,
        preview = 288.dp,
        previewEdge = 127.dp,
        bar = 131.dp,
    );

    /** How far a sign is from the top. In the smallest player the button in the middle is right under it. */
    val signEdge: Dp
        get() = if (this == Tiny) 4.dp else edge + 16.dp

    companion object {
        fun of(width: Dp, height: Dp, isTv: Boolean): ControlsSize =
            when {
                width < 240.dp || height < 160.dp -> Tiny
                width < 600.dp || height < 280.dp -> Small
                isTv -> Tv
                else -> Large
            }
    }
}
