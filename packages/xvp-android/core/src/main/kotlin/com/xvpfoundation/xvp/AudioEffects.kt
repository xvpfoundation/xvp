package com.xvpfoundation.xvp

import androidx.compose.runtime.Immutable
import java.util.Objects

/**
 * How the sound of a player sounds, see [XvpPlayer.updateAudioEffects]. Without any of these it stays as it is in the
 * media, and nothing is computed for them.
 */
@Immutable
public class AudioEffects(pitch: Float = 0f, equalizer: List<Float> = emptyList()) {

    /** How much higher everything is, from -12 to 12 semitones. The speed stays the same. */
    public val pitch: Float = pitch.checked("pitch").coerceIn(-12f, 12f)

    /**
     * How much louder each of the [bands] is, from -12 to 12 dB. If some are louder, the whole becomes quieter by as much,
     * so that nothing is distorted. Bands that are not in the list stay as they are.
     */
    public val equalizer: List<Float> =
        equalizer.take(bands.size).map { it.checked("equalizer").coerceIn(-12f, 12f) }.frozen()

    /** The same with some things changed. */
    public fun copy(pitch: Float = this.pitch, equalizer: List<Float> = this.equalizer): AudioEffects =
        AudioEffects(pitch, equalizer)

    override fun equals(other: Any?): Boolean =
        other is AudioEffects && pitch == other.pitch && equalizer == other.equalizer

    override fun hashCode(): Int = Objects.hash(pitch, equalizer)

    override fun toString(): String = "AudioEffects(pitch=$pitch, equalizer=$equalizer)"

    public companion object {

        /** The middle of each band of the [equalizer] in Hz. They are an octave apart. */
        public val bands: List<Int> = listOf(31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000).frozen()
    }
}
