package com.xvpfoundation.xvp.ui

import android.content.Context
import android.media.AudioManager
import android.view.SurfaceView
import android.view.WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.test.MouseButton
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.doubleClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.percentOffset
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performMouseInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pinch
import androidx.compose.ui.test.swipe
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.Ad
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.test.SimulatedMedia
import com.xvpfoundation.xvp.ui.Stage.Device
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class PlayerGesturesTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    /** The player is at the top of the screen, and as wide. Places are parts of its size. */
    private val picture
        get() = stage.button(if (stage.controls.isVisible) R.string.xvp_hide_controls else R.string.xvp_show_controls)

    private fun touch(gesture: TouchInjectionScope.() -> Unit) {
        picture.performTouchInput(gesture)
    }

    private fun tap(x: Float, y: Float = 0.2f) = touch { click(percentOffset(x, y)) }

    // Taps

    @Test
    fun aTapInTheMiddleAnswersAtOnce() {
        stage.play()
        tap(0.5f)
        assertFalse(stage.controls.isVisible)
        tap(0.5f)
        assertTrue(stage.controls.isVisible)
    }

    @Test
    fun aTapOnASideWaitsForASecondOne() {
        val player = stage.play().player
        rule.mainClock.autoAdvance = false
        tap(0.1f)
        stage.wait(200.milliseconds)
        assertTrue(stage.controls.isVisible)
        stage.wait(200.milliseconds)
        assertFalse(stage.controls.isVisible)
        assertTrue(player.position() < 1.seconds)
    }

    @Test
    fun twoTapsGoForwardOrBack() {
        val player = stage.play().player
        player.pause()
        player.seekTo(2.minutes)
        touch { doubleClick(percentOffset(0.9f, 0.2f)) }
        assertEquals(130.seconds, stage.position(player))
        rule.onNodeWithText("10").assertIsDisplayed()
        stage.wait(1.seconds)
        touch { doubleClick(percentOffset(0.1f, 0.2f)) }
        assertEquals(120.seconds, stage.position(player))
        assertTrue(stage.controls.isVisible)
        assertEquals(List(2) { HapticFeedbackType.SegmentTick }, stage.felt)
    }

    @Test
    fun eachFurtherTapGoesOn() {
        val player = stage.play().player
        player.pause()
        touch {
            repeat(4) {
                click(percentOffset(0.9f, 0.2f))
                advanceEventTime(200)
            }
        }
        assertEquals(30.seconds, stage.position(player))
        rule.onNodeWithText("30").assertIsDisplayed() // all of it together
        stage.wait(2.seconds)
        rule.onNodeWithText("30").assertDoesNotExist()
    }

    @Test
    fun inArabicTheLeftSideStillGoesBack() {
        val player = stage.play(language = "ar").player
        player.pause()
        player.seekTo(2.minutes)
        touch { doubleClick(percentOffset(0.1f, 0.2f)) }
        assertEquals(110.seconds, stage.position(player))
    }

    @Test
    fun whereNobodyCanSeekASideAnswersAtOnce() {
        val simulation = stage.play()
        simulation.showAd(Ad("ad", index = 0, count = 1))
        rule.waitForIdle()
        rule.mainClock.autoAdvance = false
        tap(0.1f)
        stage.wait(16.milliseconds)
        assertFalse(stage.controls.isVisible)
    }

    @Test
    fun aTapOnAButtonIsNoTapOnThePicture() {
        stage.play()
        stage.button(R.string.xvp_pause).performClick()
        assertTrue(stage.controls.isVisible)
        // Neither is one between the buttons at the bottom.
        val row = stage.button(R.string.xvp_settings)
        row.performTouchInput { click(percentOffset(-1.5f, 0.5f)) }
        stage.wait(1.seconds)
        assertTrue(stage.controls.isVisible)
    }

    @Test
    fun aTapOnAHiddenButtonShowsIt() {
        val player = stage.play().player
        stage.wait(4.seconds)
        assertFalse(stage.controls.isVisible)
        tap(0.5f, y = 0.5f)
        assertTrue(stage.controls.isVisible)
        assertTrue(player.state.value.isPlaying)
    }

    // Buttons that go

    /** Sends them away, and stops the time while one can still see them. */
    private fun fade() {
        rule.mainClock.autoAdvance = false
        rule.runOnUiThread { stage.controls.hide() }
        stage.wait(150.milliseconds)
    }

    @Test
    fun aButtonWorksAsLongAsOneSeesIt() {
        val player = stage.play().player
        fade()
        val pause = stage.button(R.string.xvp_pause)
        pause.performTouchInput { down(center) }
        stage.wait(400.milliseconds) // a slow finger, and by now it would be gone
        pause.performTouchInput { up() }
        stage.wait(16.milliseconds)
        assertIs<PlaybackStatus.Paused>(player.state.value.status)
        assertTrue(stage.controls.isVisible)
    }

    @Test
    fun oneSeesAButtonNearlyUntilItIsGone() {
        assertTrue(Going.transform(0.5f) < 0.4f)
        assertTrue(Going.transform(0.9f) < 0.9f)
    }

    @Test
    fun aButtonThatIsGoneDoesNotWork() {
        val player = stage.play().player
        fade()
        stage.wait(150.milliseconds)
        stage.button(R.string.xvp_pause).assertDoesNotExist()
        tap(0.5f, y = 0.5f)
        stage.wait(16.milliseconds)
        assertTrue(player.state.value.isPlaying)
        assertTrue(stage.controls.isVisible)
    }

    @Test
    fun aFingerBetweenButtonsThatGoBringsThemBack() {
        stage.play()
        fade()
        stage.button(R.string.xvp_settings).performTouchInput { click(percentOffset(-1.5f, 0.5f)) }
        stage.wait(1.seconds)
        assertTrue(stage.controls.isVisible)
    }

    @Test
    fun aButtonThatMakesRoomForTheSignOfASeekStillWorks() {
        val player = stage.play().player
        rule.mainClock.autoAdvance = false
        touch { doubleClick(percentOffset(0.95f, 0.2f)) }
        stage.wait(100.milliseconds)
        val pause = stage.button(R.string.xvp_pause)
        pause.performTouchInput { down(center) }
        stage.wait(300.milliseconds)
        pause.performTouchInput { up() }
        stage.wait(16.milliseconds)
        assertIs<PlaybackStatus.Paused>(player.state.value.status)
    }

    @Test
    fun anOfferBringsNothingElse() {
        val player = stage.play().player
        stage.wait(5.seconds)
        player.seekTo(31.seconds)
        stage.wait(1.seconds)
        stage.words(R.string.xvp_skip_intro).performClick()
        stage.wait(1.seconds)
        assertTrue(player.position() >= 90.seconds)
        assertFalse(stage.controls.isVisible)
    }

    // A finger that rests

    @Test
    fun aFingerThatRestsPlaysFaster() {
        val player = stage.play().player
        touch { down(percentOffset(0.2f, 0.3f)) }
        stage.wait(1.seconds)
        assertEquals(2f, player.state.value.speed)
        assertFalse(stage.controls.isVisible)
        rule.onNodeWithText("2×").assertIsDisplayed()
        assertEquals(listOf(HapticFeedbackType.LongPress), stage.felt)
        touch {
            moveTo(percentOffset(0.8f, 0.9f))
            up()
        }
        assertEquals(1f, player.state.value.speed)
        stage.wait(1.seconds)
        rule.onNodeWithText("2×").assertDoesNotExist()
        assertFalse(stage.controls.isVisible)
    }

    @Test
    fun itGoesBackToTheSpeedThatWasThere() {
        val player = stage.play(input = PlayerInput(holdSpeed = 3f)).player
        player.setSpeed(1.25f)
        touch { down(percentOffset(0.2f, 0.3f)) }
        stage.wait(1.seconds)
        assertEquals(3f, player.state.value.speed)
        touch { cancel() }
        rule.waitForIdle()
        assertEquals(1.25f, player.state.value.speed)
    }

    @Test
    fun aPausedPlayerAnAdAndTheLiveEdgeStayAsTheyAre() {
        val simulation = stage.play()
        val player = simulation.player
        fun rest() {
            touch { down(percentOffset(0.2f, 0.3f)) }
            stage.wait(1.seconds)
            assertEquals(1f, player.state.value.speed)
            touch { up() }
            rule.waitForIdle()
        }
        simulation.showAd(Ad("ad", index = 0, count = 1))
        rest()
        simulation.showAd(null)
        player.pause()
        rest()
        assertTrue(stage.felt.isEmpty())
    }

    @Test
    fun theLiveEdgeHasNothingToPlayFaster() {
        val player = stage.play(listOf(Films.river), SimulatedMedia(duration = null)).player
        player.seekToLive()
        stage.wait(1.seconds)
        touch { down(percentOffset(0.2f, 0.3f)) }
        stage.wait(1.seconds)
        assertEquals(1f, player.state.value.speed)
    }

    // A finger that moves

    @Test
    fun aListAroundThePlayerCanScroll() {
        val simulation = stage.simulation()
        val scroll = ScrollState(0)
        stage.show {
            Column(Modifier.verticalScroll(scroll)) {
                VideoPlayer(simulation.player, Modifier.fillMaxWidth())
                Spacer(Modifier.height(2000.dp))
            }
        }
        rule.onNodeWithTag(Stage.TAG).performTouchInput {
            down(percentOffset(0.8f, 0.2f))
            repeat(10) { moveBy(percentOffset(0f, -0.02f)) }
            up()
        }
        rule.waitForIdle()
        assertTrue(scroll.value > 0)
    }

    @Test
    fun ifTheAppWantsItGoesOverVolumeAndBrightness() {
        val audio = rule.activity.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        audio.setStreamVolume(AudioManager.STREAM_MUSIC, 0, 0)
        val player = stage.play(input = PlayerInput(swipes = true)).player
        rule.runOnIdle { stage.controls.hide() } // or the timeline would be under the finger
        fun swipe(x: Float) {
            touch {
                down(percentOffset(x, 0.9f))
                repeat(8) { moveBy(percentOffset(0f, -0.1f)) }
            }
        }
        swipe(0.9f)
        val loudest = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        val volume = audio.getStreamVolume(AudioManager.STREAM_MUSIC)
        assertTrue(volume > loudest * 0.6f && volume <= loudest * 0.85f, "$volume of $loudest")
        assertEquals(1f, player.state.value.volume) // that of the device moves
        touch { up() }

        val window = rule.activity.window
        assertEquals(BRIGHTNESS_OVERRIDE_NONE, window.attributes.screenBrightness)
        swipe(0.1f)
        assertTrue(window.attributes.screenBrightness > 0.9f, "${window.attributes.screenBrightness}")
        touch { up() }
    }

    @Test
    fun theBrightnessGoesBackWithThePlayer() {
        val simulation = stage.simulation()
        var isThere by mutableStateOf(true)
        stage.show {
            if (isThere) {
                VideoPlayer(simulation.player, Modifier.fillMaxWidth()) {
                    PlayerControls(simulation.player, it, input = PlayerInput(swipes = true))
                }
            }
        }
        rule.onNodeWithTag(Stage.TAG).performTouchInput {
            down(percentOffset(0.1f, 0.05f))
            repeat(5) { moveBy(percentOffset(0f, 0.03f)) }
            up()
        }
        rule.waitForIdle()
        val window = rule.activity.window
        assertTrue(window.attributes.screenBrightness in 0.01f..0.5f, "${window.attributes.screenBrightness}")
        isThere = false
        rule.waitForIdle()
        assertEquals(BRIGHTNESS_OVERRIDE_NONE, window.attributes.screenBrightness)
    }

    // The full screen

    /** @param by how much further apart the fingers are at the end */
    private fun pinch(by: Float) = touch {
        val middle = percentOffset(0.5f, 0.3f)
        val start = percentOffset(0.1f, 0f)
        pinch(middle - start, middle - start * by, middle + start, middle + start * by)
    }

    /** How wide the pictures are. */
    private val width
        get() = rule.runOnIdle { stage.views.filterIsInstance<SurfaceView>().single().width }

    @Test
    fun twoFingersFillTheFullScreenWithThePicture() {
        val player = stage.play(device = Device.PhoneOnItsSide, isWindow = true).player
        val whole = width
        pinch(by = 2f)
        stage.wait(1.seconds)
        assertTrue(width > whole * 1.2f, "$width after $whole")
        assertEquals(listOf(HapticFeedbackType.GestureThresholdActivate), stage.felt)
        pinch(by = 0.5f)
        stage.wait(1.seconds)
        assertEquals(whole, width)
        assertTrue(player.state.value.isPlaying)
        assertTrue(player.position() < 5.seconds) // and it was no tap
    }

    @Test
    fun fingersThatHardlyMoveChangeNothing() {
        stage.play(device = Device.PhoneOnItsSide, isWindow = true)
        val whole = width
        pinch(by = 1.1f)
        stage.wait(1.seconds)
        assertEquals(whole, width)
        assertTrue(stage.felt.isEmpty())
    }

    @Test
    fun aSmallPlayerAlwaysShowsAllOfThePicture() {
        stage.play()
        pinch(by = 2f)
        stage.wait(1.seconds)
        assertTrue(stage.felt.isEmpty())
    }

    @Test
    fun aFingerThatGoesDownLeavesTheFullScreen() {
        var clicks = 0
        stage.play(device = Device.PhoneOnItsSide, isWindow = true, onFullscreenClick = { clicks++ })
        fun pull(from: Float, to: Float) = touch {
            swipe(percentOffset(0.5f, from), percentOffset(0.5f, to))
        }
        pull(from = 0.3f, to = 0.4f)
        assertEquals(0, clicks) // not far enough
        pull(from = 0.05f, to = 0.5f)
        assertEquals(0, clicks) // that one is for the bars of the system
        pull(from = 0.6f, to = 0.2f)
        assertEquals(0, clicks)
        pull(from = 0.3f, to = 0.7f)
        assertEquals(1, clicks)
    }

    @Test
    fun outsideOfTheFullScreenItIsForTheListAround() {
        var clicks = 0
        stage.play(onFullscreenClick = { clicks++ })
        touch { swipe(percentOffset(0.5f, 0.3f), percentOffset(0.5f, 0.9f)) }
        assertEquals(0, clicks)
    }

    // A mouse

    @Test
    fun aClickPausesAndADoubleClickIsForTheFullScreen() {
        var fullscreenClicks = 0
        val player = stage.play(onFullscreenClick = { fullscreenClicks++ }).player
        picture.performMouseInput { click(percentOffset(0.5f, 0.2f)) }
        rule.waitForIdle()
        assertFalse(player.state.value.canPause)
        assertEquals(0, fullscreenClicks)
        stage.wait(1.seconds)
        picture.performMouseInput { click(percentOffset(0.5f, 0.2f)) }
        rule.waitForIdle()
        assertTrue(player.state.value.canPause)
        stage.wait(1.seconds)
        picture.performMouseInput { doubleClick(percentOffset(0.5f, 0.2f)) }
        rule.waitForIdle()
        assertTrue(player.state.value.canPause) // as before
        assertEquals(1, fullscreenClicks)
    }

    @Test
    fun theOtherButtonOfAMouseIsForTheApp() {
        val player = stage.play().player
        picture.performMouseInput {
            moveTo(percentOffset(0.5f, 0.2f))
            press(MouseButton.Secondary)
            release(MouseButton.Secondary)
        }
        rule.waitForIdle()
        assertTrue(player.state.value.canPause)
    }

    @Test
    fun aMouseShowsTheControlsWhereverItMoves() {
        stage.play()
        stage.wait(4.seconds)
        assertFalse(stage.controls.isVisible)
        picture.performMouseInput {
            enter(percentOffset(0.5f, 0.2f))
            moveBy(percentOffset(0.05f, 0f))
        }
        rule.waitForIdle()
        assertTrue(stage.controls.isVisible)
        stage.wait(4.seconds) // it rests, and the timeline that goes away under it is no reason to come back
        assertFalse(stage.controls.isVisible)
        picture.performMouseInput { moveBy(percentOffset(0.05f, 0f)) }
        rule.waitForIdle()
        assertTrue(stage.controls.isVisible)
        picture.performMouseInput { exit(percentOffset(1.1f, 0.2f)) }
        rule.waitForIdle()
        assertFalse(stage.controls.isVisible)
    }
}
