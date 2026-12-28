package com.xvpfoundation.xvp.ui

import android.os.LocaleList
import android.view.KeyEvent
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithText
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.test.SimulatedMedia
import com.xvpfoundation.xvp.ui.Stage.Device
import com.xvpfoundation.xvp.ui.Stage.Keys
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** With a real keyboard, and with the keys of headphones. */
@RunWith(RobolectricTestRunner::class)
class PlayerKeysTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    private fun press(key: Int, held: Duration = Duration.ZERO, meta: Int = 0) =
        stage.press(key, held, Keys.Keyboard, meta)

    /** A film that is paused, and has the focus. */
    private fun play(input: PlayerInput = PlayerInput()): XvpPlayer {
        val player = stage.play(device = Device.Tablet, hasKeys = true, input = input).player
        player.pause()
        assertEquals("Hide playback controls", stage.focused)
        return player
    }

    @Test
    fun spaceKAndEnterPlayAndPause() {
        val player = play()
        for (key in listOf(KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_K, KeyEvent.KEYCODE_ENTER)) {
            press(key)
            assertTrue(player.state.value.canPause, KeyEvent.keyCodeToString(key))
            press(key)
            assertFalse(player.state.value.canPause, KeyEvent.keyCodeToString(key))
        }
        press(KeyEvent.KEYCODE_SPACE, held = 2.seconds)
        assertTrue(player.state.value.canPause) // once, and not with each repetition
    }

    @Test
    fun arrowsGoBackAndForward() {
        val player = play()
        press(KeyEvent.KEYCODE_DPAD_RIGHT)
        press(KeyEvent.KEYCODE_DPAD_RIGHT)
        press(KeyEvent.KEYCODE_DPAD_LEFT)
        assertEquals(10.seconds, stage.position(player))
    }

    @Test
    fun anArrowThatIsHeldRunsAlongTheBar() {
        val player = play()
        press(KeyEvent.KEYCODE_DPAD_RIGHT, held = 1.seconds)
        val short = player.position()
        assertTrue(short in 10.seconds..40.seconds, "$short")
        press(KeyEvent.KEYCODE_DPAD_RIGHT, held = 4.seconds)
        val long = player.position() - short
        assertTrue(long in 60.seconds..200.seconds, "$long")
        press(KeyEvent.KEYCODE_DPAD_LEFT, held = 30.seconds)
        assertEquals(Duration.ZERO, stage.position(player))
    }

    @Test
    fun upAndDownAreForTheVolume() {
        val player = play()
        repeat(4) { press(KeyEvent.KEYCODE_DPAD_DOWN) }
        assertEquals(0.8f, player.state.value.volume, absoluteTolerance = 0.001f)
        press(KeyEvent.KEYCODE_DPAD_UP)
        assertEquals(0.85f, player.state.value.volume, absoluteTolerance = 0.001f)
        repeat(9) { press(KeyEvent.KEYCODE_DPAD_UP) }
        assertEquals(1f, player.state.value.volume)
        assertEquals("Hide playback controls", stage.focused)
    }

    @Test
    fun mSwitchesTheSoundOffAndOn() {
        val player = play()
        press(KeyEvent.KEYCODE_M)
        assertTrue(player.state.value.isMuted)
        press(KeyEvent.KEYCODE_M)
        assertFalse(player.state.value.isMuted)
        press(KeyEvent.KEYCODE_M)
        press(KeyEvent.KEYCODE_DPAD_UP) // one hears it from the lowest volume on
        assertFalse(player.state.value.isMuted)
        assertEquals(0.05f, player.state.value.volume, absoluteTolerance = 0.001f)
    }

    @Test
    fun jAndLGoLikeTheArrowsAndNumbersToThatTenth() {
        val player = play()
        press(KeyEvent.KEYCODE_L)
        press(KeyEvent.KEYCODE_L)
        press(KeyEvent.KEYCODE_J)
        assertEquals(10.seconds, stage.position(player))
        press(KeyEvent.KEYCODE_7)
        assertEquals(7.minutes, stage.position(player))
        press(KeyEvent.KEYCODE_0)
        assertEquals(Duration.ZERO, stage.position(player))
    }

    private fun checkLanguage(device: String, expected: String, vararg languages: String) {
        val previous = LocaleList.getDefault()
        try {
            LocaleList.setDefault(LocaleList.forLanguageTags(device))
            val subtitles = languages.map { Track.Subtitles(it, language = it) }
            val item = SimulatedMedia(tracks = Tracks(subtitles = subtitles))
            val player = stage.play(item = item, device = Device.Tablet, hasKeys = true).player
            press(KeyEvent.KEYCODE_C)
            assertEquals(expected, player.state.value.tracks.currentSubtitles?.language)
        } finally {
            LocaleList.setDefault(previous)
        }
    }

    @Test fun traditionalChineseInTaiwan() = checkLanguage("zh-TW", "zh-Hant", "en", "zh-Hans", "zh-Hant")

    @Test fun onlyTheTracksNameTheScript() = checkLanguage("zh-TW", "zh-Hant-TW", "en", "zh-Hant-HK", "zh-Hant-TW")

    @Test fun onlyTheDeviceNamesTheScript() = checkLanguage("zh-Hant-TW", "zh-TW", "en", "zh-HK", "zh-TW")

    @Test
    fun theRegionCannotOverrideTheScript() = checkLanguage("zh-Hant-TW", "zh-Hant-HK", "en", "zh-Hans-TW", "zh-Hant-HK")

    @Test fun theSameRegionWins() = checkLanguage("pt-BR", "pt-BR", "en", "pt-PT", "pt-BR")

    @Test fun anotherRegionStillWorks() = checkLanguage("en-US", "en-GB", "ar", "en-GB")

    @Test fun theSecondLanguageAlsoCounts() = checkLanguage("de,fr", "fr-CA", "en", "fr-CA")

    @Test
    fun cBringsBackTheSubtitlesThatWereThere() {
        val player = play()
        fun current() = player.state.value.tracks.currentSubtitles?.id
        press(KeyEvent.KEYCODE_C)
        assertEquals("s1", current()) // the language of the viewer
        press(KeyEvent.KEYCODE_C)
        assertNull(current())
        player.selectSubtitles(Films.tracks.subtitles[2])
        press(KeyEvent.KEYCODE_C)
        press(KeyEvent.KEYCODE_C)
        assertEquals("s3", current())
    }

    @Test
    fun aFilmWithoutSubtitlesHasNoKeyForThem() {
        val player = stage.play(item = SimulatedMedia(), device = Device.Tablet, hasKeys = true).player
        press(KeyEvent.KEYCODE_C)
        assertNull(player.state.value.tracks.currentSubtitles)
    }

    @Test
    fun fIsForTheFullScreen() {
        var clicks = 0
        stage.play(device = Device.Tablet, hasKeys = true, onFullscreenClick = { clicks++ })
        press(KeyEvent.KEYCODE_F)
        assertEquals(1, clicks)
    }

    @Test
    fun theSignsForLessAndMoreChangeTheSpeed() {
        val player = play()
        press(KeyEvent.KEYCODE_PERIOD, meta = KeyEvent.META_SHIFT_ON)
        press(KeyEvent.KEYCODE_PERIOD, meta = KeyEvent.META_SHIFT_ON)
        assertEquals(1.5f, player.state.value.speed)
        rule.onNodeWithText("1.5×").assertIsDisplayed()
        repeat(9) { press(KeyEvent.KEYCODE_COMMA, meta = KeyEvent.META_SHIFT_ON) }
        assertEquals(0.25f, player.state.value.speed)
        stage.wait(2.seconds)
        rule.onNodeWithText("0.25×").assertDoesNotExist()
        repeat(10) { press(KeyEvent.KEYCODE_PERIOD, meta = KeyEvent.META_SHIFT_ON) }
        assertEquals(3f, player.state.value.speed)
    }

    @Test
    fun nAndPGoThroughThePlaylist() {
        val player = stage.play(listOf(Films.house, Films.river), device = Device.Tablet, hasKeys = true).player
        press(KeyEvent.KEYCODE_N)
        assertEquals(1, player.state.value.queue.index)
        press(KeyEvent.KEYCODE_P)
        assertEquals(0, player.state.value.queue.index)
    }

    @Test
    fun pointAndCommaGoFromPictureToPicture() {
        val player = play()
        player.play()
        press(KeyEvent.KEYCODE_PERIOD)
        assertIs<PlaybackStatus.Paused>(player.state.value.status)
        val there = player.position()
        press(KeyEvent.KEYCODE_PERIOD)
        val next = player.position() - there
        assertTrue(next > Duration.ZERO && next < 1.seconds, "$next")
        press(KeyEvent.KEYCODE_COMMA)
        assertEquals(there, player.position())
    }

    @Test
    fun headphonesHaveKeysToo() {
        val player = stage.play(listOf(Films.house, Films.river), device = Device.Tablet, hasKeys = true).player
        press(KeyEvent.KEYCODE_MEDIA_PAUSE)
        assertFalse(player.state.value.canPause)
        press(KeyEvent.KEYCODE_MEDIA_PLAY)
        assertTrue(player.state.value.canPause)
        press(KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE)
        assertFalse(player.state.value.canPause)
        val before = player.position()
        press(KeyEvent.KEYCODE_MEDIA_FAST_FORWARD)
        press(KeyEvent.KEYCODE_MEDIA_FAST_FORWARD)
        press(KeyEvent.KEYCODE_MEDIA_REWIND)
        assertEquals(before + 10.seconds, player.position())
        press(KeyEvent.KEYCODE_MEDIA_NEXT)
        assertEquals(1, player.state.value.queue.index)
        press(KeyEvent.KEYCODE_MEDIA_PREVIOUS)
        assertEquals(0, player.state.value.queue.index)
    }

    @Test
    fun shortcutsOfTheAppAreNotForThePlayer() {
        val player = play()
        press(KeyEvent.KEYCODE_K, meta = KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON)
        press(KeyEvent.KEYCODE_DPAD_RIGHT, meta = KeyEvent.META_ALT_ON or KeyEvent.META_ALT_LEFT_ON)
        assertFalse(player.state.value.canPause)
        assertEquals(Duration.ZERO, stage.position(player))
    }

    @Test
    fun anAppCanSwitchThemOff() {
        val player = play(PlayerInput(keys = false))
        press(KeyEvent.KEYCODE_K)
        press(KeyEvent.KEYCODE_M)
        assertFalse(player.state.value.canPause)
        assertFalse(player.state.value.isMuted)
        press(KeyEvent.KEYCODE_ENTER) // still opens what it is on
        assertTrue(player.state.value.canPause)
    }

    @Test
    fun theFirstTabShowsWhereItGoes() {
        val player = play()
        player.play()
        stage.wait(4.seconds)
        assertFalse(stage.controls.isVisible)
        press(KeyEvent.KEYCODE_TAB)
        assertTrue(stage.controls.isVisible)
        assertEquals("Hide playback controls", stage.focused)
        press(KeyEvent.KEYCODE_TAB)
        assertEquals("Back 10 seconds", stage.focused)
    }

    @Test
    fun aButtonWithTheFocusGetsItsKeysFirst() {
        val player = play()
        repeat(3) { press(KeyEvent.KEYCODE_TAB) }
        assertEquals("Forward 10 seconds", stage.focused)
        press(KeyEvent.KEYCODE_ENTER)
        press(KeyEvent.KEYCODE_SPACE)
        assertEquals(20.seconds, stage.position(player))
        assertFalse(player.state.value.canPause)
        press(KeyEvent.KEYCODE_K)
        assertTrue(player.state.value.canPause)
    }

    @Test
    fun theTimelineHasArrowsOfItsOwn() {
        val player = play()
        player.seekTo(5.minutes)
        stage.wait(1.seconds)
        while (stage.focused != "Playback position") press(KeyEvent.KEYCODE_TAB)
        press(KeyEvent.KEYCODE_DPAD_LEFT)
        assertEquals(290.seconds, stage.position(player))
        press(KeyEvent.KEYCODE_ENTER)
        assertTrue(player.state.value.canPause)
    }
}
