package com.xvpfoundation.xvp.ui

import android.icu.util.ULocale
import android.os.LocaleList
import android.view.InputDevice
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.utf16CodePoint
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.XvpPlayer
import java.util.Locale

/** Keys of a keyboard, a remote control and headphones. A button that has the focus gets them first. */
internal class PlayerKeys(
    private val player: XvpPlayer,
    private val controls: ControlsState,
    private val timeline: TimelineState,
    private val input: PlayerInput,
    private val feedback: Feedback,
    private val isTv: Boolean,
    /** What the button for the full screen does. Null if there is none. */
    private val onFullscreen: () -> (() -> Unit)?,
    /** Shows the controls and gives them the focus. */
    private val enterControls: () -> Unit,
    /** Shows the controls and gives the focus to the timeline, so that the next key goes on there. */
    private val enterTimeline: () -> Unit,
) {
    private val arrows = ArrowKeys(timeline, input.seekStep)

    /** Those that were on before they were switched off. */
    private var lastSubtitles: Track.Subtitles? = null

    /** @param isOnPicture whether the player itself has the focus, and none of its buttons */
    fun onKey(event: KeyEvent, isOnPicture: Boolean): Boolean {
        if (event.isCtrlPressed || event.isAltPressed || event.isMetaPressed) return false
        val isPress = event.type == KeyEventType.KeyDown && event.nativeKeyEvent.repeatCount == 0
        if (isOnPicture && event.key in SideKeys) return onSideKey(event, isPress)
        val action = (if (isOnPicture) onPicture(event) else null) ?: if (input.keys) anywhere(event) else null
        if (action != null && isPress) action()
        return action != null
    }

    private fun onSideKey(event: KeyEvent, isPress: Boolean): Boolean {
        if (!input.keys || !arrows.onKey(event)) return false
        if (isPress) feedback.seeked(if (event.key == Key.DirectionLeft) -input.seekStep else input.seekStep)
        // A remote control always has the timeline in view, a keyboard only while the key runs.
        if (isTv) enterTimeline() else if (!isPress && event.type == KeyEventType.KeyDown) controls.show()
        return true
    }

    private fun onPicture(event: KeyEvent): (() -> Unit)? =
        when (event.key) {
            Key.DirectionCenter,
            Key.Enter,
            Key.NumPadEnter -> {
                {
                    player.togglePlay()
                    controls.show()
                }
            }
            Key.DirectionUp -> if (isKeyboard(event)) ({ changeVolume(VolumeStep) }) else enterControls
            Key.DirectionDown -> if (isKeyboard(event)) ({ changeVolume(-VolumeStep) }) else enterControls
            Key.Tab -> controls::show.takeIf { !controls.isVisible } // with the next press the focus goes on
            else -> null
        }

    private fun anywhere(event: KeyEvent): (() -> Unit)? =
        when (event.key) {
            Key.Spacebar,
            Key.K,
            Key.MediaPlayPause -> player::togglePlay
            Key.MediaPlay -> player::play
            Key.MediaPause,
            Key.MediaStop -> player::pause
            Key.MediaNext -> player::next
            Key.MediaPrevious -> player::previous
            Key.N -> player::next.takeIf { hasQueue }
            Key.P -> player::previous.takeIf { hasQueue }
            Key.L,
            Key.MediaFastForward,
            Key.MediaSkipForward -> ({ seek(1) })
            Key.J,
            Key.MediaRewind,
            Key.MediaSkipBackward -> ({ seek(-1) })
            Key.MediaStepForward -> player::stepForward
            Key.MediaStepBackward -> player::stepBack
            Key.M -> ::toggleMuted
            Key.C,
            Key.Captions -> ::toggleSubtitles.takeIf { subtitles.isNotEmpty() }
            Key.F -> onFullscreen()
            else -> onSign(event.utf16CodePoint.toChar())
        }

    /** Where a sign is differs from one keyboard to the next, so these go by what the key writes. */
    private fun onSign(sign: Char): (() -> Unit)? =
        when (sign) {
            '.' -> player::stepForward
            ',' -> player::stepBack
            '>' -> ({ changeSpeed(1) })
            '<' -> ({ changeSpeed(-1) })
            in '0'..'9' -> ({ jump(sign - '0') }).takeIf { timeline.canScrub }
            else -> null
        }

    private val hasQueue: Boolean
        get() = player.state.value.queue.items.size > 1

    private val subtitles: List<Track.Subtitles>
        get() = player.state.value.tracks.subtitles.filter { !it.isForced }

    private fun seek(direction: Int) {
        player.seekBy(input.seekStep * direction)
        feedback.seeked(input.seekStep * direction)
    }

    /** @param tenth of the whole film */
    private fun jump(tenth: Int) {
        val range = player.progress().range
        player.seekTo(range.start + (range.endInclusive - range.start) * (tenth / 10.0))
        controls.show() // so that one sees where that is
    }

    private fun changeSpeed(direction: Int) {
        val state = player.state.value
        if (state.isLive || state.ad != null) return
        val speeds = if (direction > 0) Speeds else Speeds.asReversed()
        val speed = speeds.find { (it - state.speed) * direction > 0 } ?: state.speed
        player.setSpeed(speed)
        feedback.changedSpeed(speed)
    }

    private fun toggleSubtitles() {
        val current = player.state.value.tracks.currentSubtitles?.takeIf { !it.isForced }
        if (current != null) {
            lastSubtitles = current
            player.selectSubtitles(null)
        } else {
            val tracks = subtitles
            player.selectSubtitles(tracks.find { it.id == lastSubtitles?.id } ?: preferred(tracks))
        }
    }

    private fun preferred(tracks: List<Track.Subtitles>): Track.Subtitles {
        val locales = LocaleList.getDefault()
        val tagged = tracks.mapNotNull { track -> track.language?.let { track to Locale.forLanguageTag(it) } }
        fun script(locale: Locale) = ULocale.addLikelySubtags(ULocale.forLocale(locale)).script
        for (index in 0 until locales.size()) {
            val device = locales[index]
            if (device.language.isEmpty()) continue
            val same = tagged.filter { it.second.language == device.language }
            same.find { it.second == device }?.let { return it.first }
            if (same.isEmpty()) continue
            val wanted = script(device)
            val compatible = same.filter { script(it.second) == wanted }
            if (device.country.isNotEmpty()) {
                compatible.find { it.second.country == device.country }?.let { return it.first }
            }
            compatible.firstOrNull()?.let { return it.first }
        }
        return tracks.first()
    }

    private fun toggleMuted() {
        val state = player.state.value
        player.setMuted(!state.isMuted)
        showVolume(if (state.isMuted) state.volume else 0f)
    }

    private fun changeVolume(by: Float) {
        val state = player.state.value
        val volume = ((if (state.isMuted) 0f else state.volume) + by).coerceIn(0f, 1f)
        player.setMuted(false)
        player.setVolume(volume)
        showVolume(volume)
    }

    private fun showVolume(volume: Float) =
        feedback.changed(if (volume == 0f) Feedback.Level.Muted else Feedback.Level.Volume, volume)

    /** With a real one, up and down are for the volume. On everything else they are the only way to the buttons. */
    private fun isKeyboard(event: KeyEvent) =
        input.keys && !isTv && event.nativeKeyEvent.device?.keyboardType == InputDevice.KEYBOARD_TYPE_ALPHABETIC

    private companion object {
        val SideKeys = setOf(Key.DirectionLeft, Key.DirectionRight)
        const val VolumeStep = 0.05f
    }
}
