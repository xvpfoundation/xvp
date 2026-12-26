package com.xvpfoundation.xvp

import androidx.compose.runtime.Immutable
import java.util.Objects

/** How the sound of a player gets along with the device and other apps. */
@Immutable
public class AudioOptions(
    /** What there is to hear, by which Android chooses its sound processing. */
    public val content: AudioContent = AudioContent.Movie,
    /** What happens to the sound of other apps when this player starts. */
    public val otherAudio: OtherAudio = OtherAudio.Stops,
    /** Whether it pauses when headphones go away, before the speaker can be heard. */
    public val pausesWhenUnplugged: Boolean = true,
) {
    override fun equals(other: Any?): Boolean =
        this === other ||
            other is AudioOptions &&
                content == other.content &&
                otherAudio == other.otherAudio &&
                pausesWhenUnplugged == other.pausesWhenUnplugged

    override fun hashCode(): Int = Objects.hash(content, otherAudio, pausesWhenUnplugged)

    override fun toString(): String =
        "AudioOptions(content=$content, otherAudio=$otherAudio, pausesWhenUnplugged=$pausesWhenUnplugged)"
}

/** What there is to hear. Android chooses its sound processing by it, and speech pauses where music gets quieter. */
public enum class AudioContent {
    /** The sound of a film, a series or another video. */
    Movie,
    /** Songs and all other music. */
    Music,
    /** Somebody who speaks, as in a podcast. It pauses where other sound would get quieter. */
    Speech,
}

/** What happens to the sound of other apps. */
public enum class OtherAudio {
    /** It stops and does not come back, as for a film. */
    Stops,

    /** It pauses and goes on afterwards, as for a voice message. */
    Pauses,

    /** It gets quieter for a while, as for a spoken direction. */
    GetsQuieter,

    /** It goes on, as beside a game. */
    GoesOn,
}
