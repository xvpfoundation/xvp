package com.xvpfoundation.xvp.ui

import android.view.View
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.onConsumedWindowInsetsChanged
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.offset
import kotlin.math.roundToInt

/**
 * How far words and buttons stay away from the sides of the player, so that no bar of the system and no camera is on
 * top of them.
 *
 * `recalculateWindowInsets` of Compose does nearly the same. But it forgets what a parent has consumed, and it knows
 * only the place inside of a ComposeView, so an [XvpPlayerView] in the middle of a page would seem to fill the window.
 */
@Stable
internal class Margins(
    private val insets: WindowInsets,
    private val density: Density,
    private val direction: LayoutDirection,
    private val view: View,
) {
    /** What a parent has taken care of. */
    private var consumed: WindowInsets by mutableStateOf(WindowInsets(0, 0, 0, 0))

    /** How far the player is away from the sides of its window. Null until it has a place. */
    private var distance: Sides? by mutableStateOf(null)

    /** They change with the bars, and in a page that scrolls only at the edge of the window. */
    val sides: Sides by derivedStateOf {
        val distance = distance ?: return@derivedStateOf Sides()
        fun rest(inset: Int, consumed: Int, distance: Int) = (inset - maxOf(consumed, distance)).coerceAtLeast(0)
        Sides(
            rest(insets.getLeft(density, direction), consumed.getLeft(density, direction), distance.left),
            rest(insets.getTop(density), consumed.getTop(density), distance.top),
            rest(insets.getRight(density, direction), consumed.getRight(density, direction), distance.right),
            rest(insets.getBottom(density), consumed.getBottom(density), distance.bottom),
        )
    }

    fun consume(insets: WindowInsets) {
        consumed = insets
    }

    fun place(player: LayoutCoordinates) {
        if (!player.isAttached) return
        val position = player.positionInWindow()
        val x = position.x.roundToInt()
        val y = position.y.roundToInt()
        val window = view.rootView
        distance = Sides(x, y, window.width - x - player.size.width, window.height - y - player.size.height)
    }
}

/** What is at each side, in pixels. */
internal data class Sides(val left: Int = 0, val top: Int = 0, val right: Int = 0, val bottom: Int = 0)

@Composable
internal fun rememberMargins(insets: WindowInsets): Margins {
    val density = LocalDensity.current
    val direction = LocalLayoutDirection.current
    val view = LocalView.current
    return remember(insets, density, direction, view) { Margins(insets, density, direction, view) }
}

/** For something as large as the player. Finds out how wide [margins] have to be, and keeps its content inside. */
internal fun Modifier.margins(margins: Margins): Modifier =
    onConsumedWindowInsetsChanged(margins::consume)
        .onGloballyPositioned(margins::place) // a view around it can move, and then nothing is laid out here
        .layout { measurable, constraints ->
            layout(constraints.maxWidth, constraints.maxHeight) {
                // The place is not known before, and already the first frame should be right.
                coordinates?.let(margins::place)
                val sides = margins.sides
                measurable.measure(constraints.without(sides)).place(sides.left, sides.top)
            }
        }

/** For something that comes later, and is not inside of [margins]. */
internal fun Modifier.marginPadding(margins: Margins): Modifier = layout { measurable, constraints ->
    val sides = margins.sides
    val placeable = measurable.measure(constraints.without(sides))
    val width = constraints.constrainWidth(placeable.width + sides.left + sides.right)
    val height = constraints.constrainHeight(placeable.height + sides.top + sides.bottom)
    layout(width, height) { placeable.place(sides.left, sides.top) }
}

private fun Constraints.without(sides: Sides) = offset(-sides.left - sides.right, -sides.top - sides.bottom)
