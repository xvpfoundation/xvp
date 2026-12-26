package com.xvpfoundation.xvp.ui

import androidx.compose.runtime.Immutable
import java.util.Objects
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/**
 * How the controls answer to fingers and keys.
 *
 * In the full screen, two fingers also zoom the picture until it fills the display, and a finger that goes down leaves.
 */
@Immutable
public class PlayerInput(
    /** How far a double tap or an arrow key goes. Zero switches both off. */
    public val seekStep: Duration = 10.seconds,
    /** How fast it plays while a finger rests on the picture. 1 switches it off. */
    public val holdSpeed: Float = 2f,
    /**
     * Whether a finger that moves up or down changes the volume on the right and the brightness on the left. Then it
     * does not leave the full screen.
     */
    public val swipes: Boolean = false,
    /**
     * Whether keys work: space or K plays, J and L go back and forward like the arrows, 0 to 9 go to that tenth, point
     * and comma show the next and the previous picture, < and > change the speed, M is for the sound, C for subtitles, F
     * for the full screen, N and P for the playlist. The keys of remote controls and headphones work, too.
     */
    public val keys: Boolean = true,
) {
    override fun equals(other: Any?): Boolean =
        this === other ||
            other is PlayerInput &&
                seekStep == other.seekStep &&
                holdSpeed == other.holdSpeed &&
                swipes == other.swipes &&
                keys == other.keys

    override fun hashCode(): Int = Objects.hash(seekStep, holdSpeed, swipes, keys)

    override fun toString(): String =
        "PlayerInput(seekStep=$seekStep, holdSpeed=$holdSpeed, swipes=$swipes, keys=$keys)"
}
