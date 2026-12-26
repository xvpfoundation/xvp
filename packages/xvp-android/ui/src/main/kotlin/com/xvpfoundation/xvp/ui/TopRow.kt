package com.xvpfoundation.xvp.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp

/**
 * The way out of the player, and beside it what plays. The title goes when something else needs its place, the way out
 * does not.
 *
 * @param room how high both may be, in pixels
 * @param onPress what happens when somebody presses a button in here
 */
@Composable
internal fun TopRow(
    navigation: @Composable () -> Unit,
    title: @Composable () -> Unit,
    hasNavigation: Boolean,
    hasTitle: Boolean,
    size: ControlsSize,
    room: Density.() -> Float,
    onPress: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val isTv = size == ControlsSize.Tv
    Row(
        modifier.fillMaxWidth().padding(start = size.side, top = if (isTv) 4.dp else 16.dp, end = size.side),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        AnimatedVisibility(
            visible = hasNavigation,
            modifier = Modifier.withIconAtTheEdge().coversVideo(hasNavigation).onPress(onPress),
            enter = Come,
            exit = Go,
        ) {
            navigation()
        }
        AnimatedVisibility(
            visible = hasTitle,
            modifier =
                Modifier.weight(1f)
                    .fillMaxWidth(if (isTv) 0.7f else 1f)
                    .padding(bottom = 4.dp)
                    // The first line is always there, also if it comes close to the button.
                    .maxHeight { maxOf(room() - 20.dp.toPx(), size.title.toPx() * 1.5f) }
                    .coversVideo(hasTitle)
                    .onPress(onPress),
            enter = Come,
            exit = Go,
        ) {
            title()
        }
    }
}

/** A button has 12 dp around its icon. These may reach into the margin, so that the icon is in one line with words. */
private fun Modifier.withIconAtTheEdge(): Modifier = layout { measurable, constraints ->
    val button = measurable.measure(Constraints(maxWidth = constraints.maxWidth))
    val around = 12.dp.roundToPx()
    layout((button.width - around).coerceAtLeast(0), (button.height - 2 * around).coerceAtLeast(0)) {
        button.placeRelative(-around, -around)
    }
}

/** As `heightIn`, but nothing is composed again while a bar of the system slides in. */
private fun Modifier.maxHeight(pixels: Density.() -> Float): Modifier = layout { measurable, constraints ->
    val height = pixels().toInt().coerceIn(0, constraints.maxHeight)
    val placeable = measurable.measure(constraints.copy(minHeight = 0, maxHeight = height))
    layout(placeable.width, placeable.height) { placeable.place(0, 0) }
}
