package com.xvpfoundation.xvp

/** Whether Android lets the player be heard. */
internal enum class Focus {
    /** Nobody has asked. */
    None,

    /** The answer is on its way. */
    Asked,
    Granted,

    /** Another app has the sound for now. Android says when it is over. */
    Held,
}

/**
 * What the engine knows about the viewer, the open item and the device, and what follows from that for playback. It asks
 * nobody, so that every rule can be tested.
 */
internal data class Situation(
    val audio: AudioOptions = AudioOptions(),
    val isTelevision: Boolean = false,

    // What the viewer and the app want.
    val wantsToPlay: Boolean = false,
    val volume: Double = 1.0,
    val playsInBackground: Boolean = false,

    // What is open. Null means that the media has not said it yet.
    val isOpen: Boolean = false,
    val hasSound: Boolean? = null,
    val hasPictures: Boolean? = null,

    // What the device says.
    val focus: Focus = Focus.None,
    /** Whether anybody can see the app. */
    val isSeen: Boolean = true,
    /** Whether the last place for the pictures has been gone for a while. */
    val hasLostSurface: Boolean = false,
) {
    /** Null until the media says whether it has sound. */
    private val needsFocus: Boolean?
        get() = if (volume == 0.0 || audio.otherAudio == OtherAudio.GoesOn) false else hasSound

    /** Why it stands although the viewer wants to play. Null if nothing is in the way. */
    val hold: PauseReason?
        get() {
            val isVideo = hasPictures == true
            // A television has one app at a time, and Google wants a video there to stop with it.
            val needsViewer = !playsInBackground || isVideo && isTelevision
            return when {
                !wantsToPlay || !isOpen -> null
                focus == Focus.Held && needsFocus != false -> PauseReason.OtherApp
                needsViewer && (!isSeen || isVideo && hasLostSurface) -> PauseReason.Background
                else -> null
            }
        }

    /**
     * Whether Rust may play.
     *
     * @param isPlaying whether it does already. Sound that comes back then does not stop the pictures until Android has
     *   answered
     */
    fun plays(isPlaying: Boolean): Boolean {
        val isAllowed = needsFocus == false || focus == Focus.Granted || focus == Focus.Asked && isPlaying
        return wantsToPlay && hold == null && isAllowed
    }

    /** Whether to ask Android now. */
    val asksForFocus: Boolean
        get() = focus == Focus.None && wantsToPlay && isOpen && hold == null && needsFocus == true

    /** Whether to let go of what Android has given, or of the question. */
    val givesFocusBack: Boolean
        get() =
            when {
                focus == Focus.None -> false
                !isOpen || needsFocus == false -> true
                focus != Focus.Granted -> !wantsToPlay
                // Other apps have stopped for good, so this can stay. Then the next play is a moment earlier.
                audio.otherAudio == OtherAudio.Stops -> false
                // They wait until this is over.
                else -> !wantsToPlay || hold != null
            }

    /** Whether headphones that go away would let the speaker be heard. */
    fun isHeard(isPlaying: Boolean): Boolean = isPlaying && hasSound == true && volume > 0
}
