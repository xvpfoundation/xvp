package com.xvpfoundation.xvp.ui

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import java.util.Objects

/** The colors of the controls. */
@Immutable
public class PlayerColors(
    /** Texts, icons and the rail of the timeline. */
    public val content: Color = Color.White,
    /** What was played, what is selected and what has the focus. */
    public val accent: Color = Color.White,
    /** The mark for live. */
    public val live: Color = Color.Red,
    /** The shade behind the controls. */
    public val scrim: Color = Color.Black.copy(alpha = 0.5f),
) {
    /** What one can read on [accent]. */
    internal val onAccent: Color
        get() = if (accent.luminance() > 0.4f) Color.Black else Color.White

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is PlayerColors &&
                content == other.content &&
                accent == other.accent &&
                live == other.live &&
                scrim == other.scrim

    override fun hashCode(): Int = Objects.hash(content, accent, live, scrim)

    override fun toString(): String = "PlayerColors(content=$content, accent=$accent, live=$live, scrim=$scrim)"
}
