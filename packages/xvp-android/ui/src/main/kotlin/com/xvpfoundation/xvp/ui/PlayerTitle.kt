@file:JvmName("PlayerTitleKt")

package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.foundation.text.modifiers.TextAutoSizeLayoutScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xvpfoundation.xvp.XvpPlayer

/**
 * What is playing and who it is from, as [PlayerControls] show it.
 *
 * The size of the words follows from the width. The second line is only there if the height is enough for both.
 */
@Composable
public fun PlayerTitle(player: XvpPlayer, modifier: Modifier = Modifier, colors: PlayerColors = PlayerColors()) {
    val state by player.state.collectAsStateWithLifecycle()
    val title = state.metadata.title ?: return
    val isTv = isTv()
    FittingColumn(modifier.fillMaxWidth()) {
        PlayerText(
            text = title,
            color = colors.content,
            size = ControlsSize.Large.title,
            modifier = Modifier.fillMaxWidth().semantics { heading() },
            weight = FontWeight.SemiBold,
            autoSize = SizeOfRoom(isTv, isTitle = true),
        )
        state.metadata.artist?.let {
            PlayerText(
                text = it,
                color = colors.content.part(0.75f),
                size = ControlsSize.Large.text,
                modifier = Modifier.fillMaxWidth(),
                autoSize = SizeOfRoom(isTv, isTitle = false),
            )
        }
    }
}

/** The same sizes as those of the controls. These cannot tell the title theirs, because an app can fill its slot. */
private data class SizeOfRoom(val isTv: Boolean, val isTitle: Boolean) : TextAutoSize {
    override fun TextAutoSizeLayoutScope.getFontSize(constraints: Constraints, text: AnnotatedString): TextUnit {
        val size =
            when {
                constraints.maxWidth < 480.dp.toPx() -> ControlsSize.Small
                isTv -> ControlsSize.Tv
                else -> ControlsSize.Large
            }
        return if (isTitle) size.title else size.text
    }
}

/** Puts its children under each other, as many as there is room for, but the first one always. */
@Composable
private fun FittingColumn(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Layout(content, modifier) { measurables, constraints ->
        val gap = 2.dp.roundToPx()
        val lines = measurables.map { it.measure(Constraints(maxWidth = constraints.maxWidth)) }
        var height = 0
        val fitting =
            lines.takeWhile {
                val end = (if (height == 0) 0 else height + gap) + it.height
                val isThere = height == 0 || end <= constraints.maxHeight
                if (isThere) height = end
                isThere
            }
        layout(constraints.maxWidth, height) {
            var y = 0
            for (line in fitting) {
                line.place(0, y)
                y += line.height + gap
            }
        }
    }
}
