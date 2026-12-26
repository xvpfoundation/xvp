package com.xvpfoundation.xvp

import androidx.compose.runtime.Immutable

/** What the player does, or why it does nothing. The list is complete, so a `when` needs no `else`. */
@Immutable
public sealed interface PlaybackStatus {

    /** There is nothing to play. */
    public data object Idle : PlaybackStatus

    /** It will play as soon as the first picture or sound is there. */
    public data object Loading : PlaybackStatus

    /** The clock runs. During a seek it stands still for a moment, see [PlayerState.isSeeking]. */
    public data object Playing : PlaybackStatus

    /** The first picture or sound is there, but there is not enough media to play on. The picture stands still. */
    public data object Buffering : PlaybackStatus

    /**
     * The connection is gone, and all that was loaded has been played. It tries again by itself. While the device has
     * no network at all, it waits for one.
     */
    @Immutable
    public class Reconnecting(
        /** 1 for the first try. */
        public val attempt: Int = 1
    ) : PlaybackStatus {
        override fun equals(other: Any?): Boolean = other is Reconnecting && attempt == other.attempt

        override fun hashCode(): Int = attempt

        override fun toString(): String = "Reconnecting(attempt=$attempt)"
    }

    /**
     * The viewer wants to play, but something holds it for now. It goes on by itself.
     *
     * @property reason what holds it
     */
    @Immutable
    public class Interrupted(public val reason: PauseReason) : PlaybackStatus {
        override fun equals(other: Any?): Boolean = other is Interrupted && reason == other.reason

        override fun hashCode(): Int = reason.hashCode()

        override fun toString(): String = "Interrupted(reason=$reason)"
    }

    /**
     * It waits for [XvpPlayer.play]. Whether the picture is there already says [PlayerState.isReady].
     *
     * @property reason who or what has paused it
     */
    @Immutable
    public class Paused(public val reason: PauseReason = PauseReason.Requested) : PlaybackStatus {
        override fun equals(other: Any?): Boolean = other is Paused && reason == other.reason

        override fun hashCode(): Int = reason.hashCode()

        override fun toString(): String = "Paused(reason=$reason)"
    }

    /** The queue has played to its end. [XvpPlayer.play] starts it over. */
    public data object Ended : PlaybackStatus

    /**
     * The item cannot be played. [XvpPlayer.play] tries again at the same place.
     *
     * @property error why it cannot be played, also in [PlayerState.error]
     */
    @Immutable
    public class Failed(public val error: XvpException) : PlaybackStatus {
        /** Two failures are the same only if they have the same [error], as an object. */
        override fun equals(other: Any?): Boolean = other is Failed && error == other.error

        override fun hashCode(): Int = error.hashCode()

        override fun toString(): String = "Failed(error=$error)"
    }
}

/** Why a player that could play does not. More reasons can come, so a `when` needs an `else`. */
@JvmInline
public value class PauseReason private constructor(private val name: String) {

    override fun toString(): String = name

    public companion object {

        /** Somebody called [XvpPlayer.pause], or nobody has called [XvpPlayer.play] yet. */
        public val Requested: PauseReason = PauseReason("Requested")

        /** Another app has the sound: for a moment, such as a call, if interrupted, and for good if paused. */
        public val OtherApp: PauseReason = PauseReason("OtherApp")

        /** Nobody can see it: the app went to the background, or the last place for its pictures is gone. */
        public val Background: PauseReason = PauseReason("Background")

        /** The headphones or the speaker went away. */
        public val Disconnected: PauseReason = PauseReason("Disconnected")

        /** Android does not let the app play sound now. */
        public val NotAllowed: PauseReason = PauseReason("NotAllowed")
    }
}
