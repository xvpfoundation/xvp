package com.xvpfoundation.xvp

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update

/**
 * What an app sees of a player. The core draws it under its lock, so that all of it belongs to one moment. It is shown
 * when the lock is free again, because a collector can run at once, and can call the next command.
 */
internal class Screen {

    /** All that there is to see at one moment. A part that has not changed keeps its number. */
    private class Picture(
        val item: OpenItem? = null,
        /** Ends the subtitles of the item before. */
        val silence: Version<List<Cue>> = Version(0, emptyList()),
        val state: Version<PlayerState> = Version(0, PlayerState()),
        val cues: Version<List<Cue>> = Version(0, emptyList()),
        val motion: Version<Motion> = Version(0, Motion()),
        val output: Version<VideoOutput?> = Version(0, null),
        val wish: Version<Boolean> = Version(0, false),
    ) {
        /** That of the last change. */
        val number: Long
            get() = listOf(silence, state, cues, motion, output, wish).maxOf { it.number }
    }

    @Volatile private var picture = Picture()
    private var changes = 0L

    private val states = Newest(PlayerState())
    private val lines = Newest(emptyList<Cue>())
    private val motions = Newest(Motion())
    private val outputs = Newest<VideoOutput?>(null)
    private val numbers = MutableStateFlow(0L)

    val state: StateFlow<PlayerState>
        get() = states

    val cues: StateFlow<List<Cue>>
        get() = lines

    val motion: StateFlow<Motion>
        get() = motions

    /** The place that shows a picture of the current item. */
    val output: StateFlow<VideoOutput?>
        get() = outputs

    /**
     * The number of the last change of all this. The flows above say nothing of a change that was taken back before their
     * collector had its turn. This one does.
     */
    val change: StateFlow<Long>
        get() = numbers

    /** The last state that was drawn. Perhaps nobody has seen it yet. */
    val drawn: PlayerState
        get() = picture.state.value

    /** What [change] says as soon as it is shown. */
    val drawnNumber: Long
        get() = picture.number

    /** The subtitles that belong to it. */
    val drawnCues: List<Cue>
        get() = picture.cues.value

    /**
     * Draws the next picture. Only for who has the lock of the core.
     *
     * @param wish whether somebody wants it to play. At the end the state does not say it
     */
    fun draw(
        item: OpenItem?,
        state: PlayerState,
        cues: List<Cue>,
        motion: Motion,
        output: VideoOutput?,
        wish: Boolean = false,
    ) {
        val before = picture
        val isOther = item !== before.item
        // With a number of its own, because the subtitles of the new item come after it.
        val silence = if (isOther) Version(++changes, emptyList<Cue>()) else before.silence
        changes++
        picture =
            Picture(
                item = item,
                silence = silence,
                state = before.state.next(state),
                cues = (if (isOther) silence else before.cues).next(cues),
                motion = before.motion.next(motion),
                output = before.output.next(output),
                wish = before.wish.next(wish),
            )
    }

    private fun <T> Version<T>.next(value: T): Version<T> = if (value == this.value) this else Version(changes, value)

    /** Shows what was drawn last. If another thread is faster with something newer, that stays. */
    fun show() {
        val picture = picture
        lines.show(picture.silence)
        states.show(picture.state)
        lines.show(picture.cues)
        motions.show(picture.motion)
        outputs.show(picture.output)
        numbers.update { maxOf(it, picture.number) }
    }
}
