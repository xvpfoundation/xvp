package com.xvpfoundation.xvp.ui

import android.graphics.Bitmap
import android.graphics.Rect
import android.view.InputDevice
import android.view.KeyEvent
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.ui.Viewer.Companion.HIDE
import com.xvpfoundation.xvp.ui.Viewer.Companion.SHOW
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** The controls with the real engine, a real display and real touches. */
@RunWith(AndroidJUnit4::class)
class PlayerOnDeviceTest {
    @get:Rule internal val viewer = Viewer()

    /** Where the player is. */
    private val place: Rect
        get() {
            var place: Rect? = null
            viewer.await("the player") {
                place = viewer.find(SHOW) ?: viewer.find(HIDE)
                place != null
            }
            return checkNotNull(place)
        }

    private fun awaitPlaying() = viewer.await("playing", patience = 20.seconds) { viewer.state.isPlaying }

    /** Opens a film that waits, because then its controls stay. */
    private fun openPaused(film: String = "stream", isFullscreen: Boolean = false, device: String? = null) {
        viewer.open(film) {
            putExtra("plays", false)
            putExtra("fullscreen", isFullscreen)
            putExtra("device", device)
        }
        viewer.await("ready", patience = 20.seconds) { viewer.state.isReady }
    }

    // Playing

    /** They go after three seconds, and a finger that is on its way then does not see that. */
    @Test
    fun aButtonThatFadesStillWorks() {
        viewer.open("stream") { putExtra("repeats", true) }
        viewer.await("playback", 20.seconds) { viewer.state.isPlaying && viewer.state.isReady }
        val pause = viewer.awaitName("Pause")
        var tries = 0
        while (viewer.state.isPlaying && tries++ < 5) {
            // Android tells of it up to a tenth of a second later than one sees it, and they fade for a quarter of one.
            viewer.await("controls that go", 10.seconds) { viewer.activity.controls?.isVisible == false }
            // On a busy device a tap can still be too late. Then it brings them back.
            viewer.tap(pause.exactCenterX(), pause.exactCenterY())
            Thread.sleep(500)
            assertTrue(viewer.find(Viewer.HIDE) != null)
        }
        assertFalse(viewer.state.isPlaying)
    }

    @Test
    fun aFilmPlaysItsControlsGoAwayAndThenNothingIsDrawn() {
        viewer.open("stream/master.m3u8") { putExtra("repeats", true) }
        awaitPlaying()
        viewer.await("controls that hide", patience = 20.seconds) { viewer.find(SHOW) != null }
        viewer.awaitNo("Pause")
        assertTrue(viewer.look().isColorful(place), "the picture is black")
        val frames = viewer.countFrames(3.seconds)
        assertTrue(frames < 10, "$frames frames of the UI, and nothing in it has changed")
    }

    @Test
    fun aTapPlaysAndPauses() {
        openPaused()
        viewer.awaitName("Play").run { viewer.tap(exactCenterX(), exactCenterY()) }
        awaitPlaying()
        viewer.click("Pause")
        viewer.await("paused") { viewer.state.status is PlaybackStatus.Paused }
    }

    @Test
    fun twoTapsAtASideSkip() {
        openPaused()
        val y = place.exactCenterY()
        viewer.tapTwice(place.left + place.width() * 0.96f, y)
        viewer.await("ten seconds on") { viewer.player.position() >= 9.seconds }
        viewer.tapTwice(place.left + place.width() * 0.04f, y)
        viewer.await("back") { viewer.player.position() < 4.seconds }
    }

    @Test
    fun aFingerOnTheTimelineShowsSmallPicturesAndSeeks() {
        openPaused()
        val line = viewer.awaitName("Playback position")
        val x = line.left + line.width() * 0.7f
        val before = viewer.look()
        val finger = viewer.Finger()
        finger.down(line.left + line.width() * 0.3f, line.exactCenterY())
        finger.move(x, line.exactCenterY())
        viewer.await("a small picture") {
            // It is above the finger, at half of the height of the player.
            val spot = Rect(-1, -1, 1, 1).apply { offset(x.toInt(), place.centerY()) }
            viewer.look().getPixel(spot.left, spot.top) != before.getPixel(spot.left, spot.top)
        }
        finger.up()
        viewer.await("the place of the finger") { viewer.player.position() in 7.seconds..10.seconds }
    }

    // Choosing

    @Test
    fun subtitlesAreInTheMenuAndThenOnThePicture() {
        openPaused()
        viewer.click("Subtitles")
        viewer.awaitName("Size and style") // Android has a page for it
        viewer.click("English")
        viewer.await("English subtitles") { viewer.state.tracks.currentSubtitles?.language == "en" }
        viewer.player.seekTo(5.seconds)
        viewer.await("words") { viewer.player.cues.value.isNotEmpty() }
    }

    @Test
    fun twoLanguagesCanTradePlacesWhilePaused() {
        openPaused("Bilingual.mp4", isFullscreen = true, device = "tablet")
        fun choose(label: String, vararg words: String) {
            viewer.click("Subtitles")
            viewer.click(label)
            viewer.await(label) { viewer.player.cues.value.map { it.text } == words.toList() }
        }
        choose("English", "One")
        choose("Second language · German", "One", "Eins")
        choose("German", "Eins")
        choose("Second language · English", "Eins", "One")
        choose("Second language · Off", "Eins")
        choose("Off")
    }

    @Test
    fun soundAndQualityChange() {
        openPaused()
        viewer.click("Settings")
        viewer.click("Audio")
        viewer.click("German")
        viewer.await("German") { viewer.state.tracks.currentAudio?.language == "de" }
        viewer.click("Settings")
        viewer.click("Quality")
        viewer.click("90p")
        viewer.await("the small one") { viewer.state.tracks.selectedVideo?.size?.height == 90 }
        viewer.player.play()
        viewer.await("the end", patience = 60.seconds) { viewer.state.status == PlaybackStatus.Ended }
        viewer.awaitName("Play again")
    }

    // What can go wrong

    @Test
    fun aServerThatComesBackPlaysAfterTryAgain() {
        viewer.films.mood = FilmServer.Mood.Broken
        viewer.open("stream")
        viewer.awaitName("Try again", patience = 60.seconds) // the player has tried some times itself
        assertIs<XvpException.Http>(viewer.state.error)
        viewer.films.mood = FilmServer.Mood.Fine
        viewer.click("Try again")
        awaitPlaying()
        viewer.awaitNo("Try again")
    }

    // Live

    @Test
    fun aLiveStreamSaysSoAndLeadsBackToNow() {
        viewer.open("live")
        awaitPlaying()
        assertTrue(viewer.state.isLive)
        viewer.awaitName("LIVE")
        viewer.player.seekBy((-30).seconds)
        viewer.click("Go live")
        viewer.awaitName("LIVE")
    }

    // The screen

    @Test
    fun theFullScreenKeepsThePlayerAndItsPicture() {
        openPaused()
        val player = viewer.player
        viewer.click("Full screen")
        viewer.await("full screen") { viewer.activity.isFullscreen }
        viewer.awaitName("Exit full screen")
        viewer.await("a picture") { viewer.look().run { isColorful(Rect(0, height / 3, width, height * 2 / 3)) } }
        assertSame(player, viewer.player)
        viewer.press(KeyEvent.KEYCODE_BACK, InputDevice.SOURCE_KEYBOARD)
        viewer.awaitName("Full screen")
        assertTrue(viewer.state.isReady)
    }

    @Test
    fun aFingerThatGoesDownLeavesTheFullScreen() {
        openPaused(isFullscreen = true)
        val place = place
        val finger = viewer.Finger()
        finger.down(place.exactCenterX(), place.top + place.height() * 0.3f)
        finger.move(place.exactCenterX(), place.top + place.height() * 0.6f)
        finger.up()
        viewer.await("the small player") { !viewer.activity.isFullscreen }
    }

    @Test
    fun twoFingersFillTheScreen() {
        openPaused(isFullscreen = true)
        val place = place
        // The film is wide and the phone is high, so there is nothing above the film.
        val above = Rect(place.left, place.top + place.height() / 6, place.right, place.top + place.height() / 4)
        assertFalse(viewer.look().isColorful(above))
        viewer.spread()
        viewer.await("a picture everywhere") { viewer.look().isColorful(above) }
        viewer.pinch()
        viewer.await("the whole picture again") { !viewer.look().isColorful(above) }
    }

    @Test
    fun aViewThatIsTheWholeWindowStaysAwayFromTheBarsOfTheSystem() {
        viewer.open("stream") {
            putExtra("plays", false)
            putExtra("view", true)
        }
        val title = viewer.awaitName("Two birds at sea")
        val line = viewer.awaitName("Playback position")
        val bars = checkNotNull(ViewCompat.getRootWindowInsets(viewer.activity.window.decorView))
        val edges = bars.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
        assertTrue(title.top >= edges.top, "$title under $edges")
        assertTrue(line.bottom <= viewer.activity.window.decorView.height - edges.bottom, "$line under $edges")
        viewer.click("Back")
        viewer.await("the way back") { viewer.activity.isFinishing }
    }

    @Test
    fun whoeverTurnsTheDeviceGoesOnWithTheSamePlayer() {
        viewer.open("stream") { putExtra("repeats", true) }
        awaitPlaying()
        val player = viewer.player
        val before = viewer.activity
        viewer.turn()
        assertTrue(before !== viewer.activity)
        viewer.await("the same player") { viewer.player === player }
        awaitPlaying()
        viewer.await("a picture") { viewer.look().isColorful(place) }
    }

    // Keys

    @Test
    fun aRemoteControlReachesEverythingAndNeverGetsLost() {
        openPaused(isFullscreen = true, device = "tv")
        viewer.await("the button that plays from the start") { viewer.focused == "Play" }
        val keys = listOf(KeyEvent.KEYCODE_DPAD_DOWN) + List(5) { KeyEvent.KEYCODE_DPAD_RIGHT }
        val seen = keys.map {
            viewer.press(it)
            viewer.focused
        }
        assertEquals(listOf("Play", "Morning", "Subtitles", "Settings", "Full screen"), seen.distinct())
        viewer.press(KeyEvent.KEYCODE_DPAD_UP)
        assertEquals("Playback position", viewer.focused)
        viewer.press(KeyEvent.KEYCODE_DPAD_DOWN)
        assertEquals("Play", viewer.focused)
        repeat(3) { viewer.press(KeyEvent.KEYCODE_DPAD_RIGHT) }
        assertEquals("Settings", viewer.focused)
        viewer.press(KeyEvent.KEYCODE_DPAD_CENTER)
        viewer.await("the menu") { viewer.focused == "Quality" }
        viewer.press(KeyEvent.KEYCODE_BACK)
        viewer.await("the button that opened it") { viewer.focused == "Settings" }
    }

    /** Whether there is a picture, and not one color or a few. */
    private fun Bitmap.isColorful(place: Rect): Boolean {
        val step = maxOf(1, minOf(place.width(), place.height()) / 12)
        val colors = buildSet {
            for (y in place.top..<place.bottom step step) {
                for (x in place.left..<place.right step step) add(getPixel(x, y) and 0xF0F0F0)
            }
        }
        return colors.size > 12
    }
}
