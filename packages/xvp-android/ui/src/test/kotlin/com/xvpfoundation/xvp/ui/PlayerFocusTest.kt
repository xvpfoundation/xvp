package com.xvpfoundation.xvp.ui

import android.view.KeyEvent.KEYCODE_BACK
import android.view.KeyEvent.KEYCODE_DPAD_CENTER
import android.view.KeyEvent.KEYCODE_DPAD_DOWN
import android.view.KeyEvent.KEYCODE_DPAD_LEFT
import android.view.KeyEvent.KEYCODE_DPAD_RIGHT
import android.view.KeyEvent.KEYCODE_DPAD_UP
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.Ad
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.test.SimulatedMedia
import com.xvpfoundation.xvp.ui.Stage.Device
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** With a remote control there is nothing but the focus. */
@RunWith(RobolectricTestRunner::class)
class PlayerFocusTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    private fun press(vararg keys: Int) = keys.forEach { stage.press(it) }

    private fun goBack() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        stage.wait(1.seconds)
    }

    // The controls come and go

    @Test
    fun aPlayerThatFillsTheScreenHasItFromTheStart() {
        stage.play(device = Device.Tv)
        assertEquals("Pause", stage.focused)
        stage.wait(4.seconds)
        assertFalse(stage.controls.isVisible)
        assertEquals("Show playback controls", stage.focused)
    }

    @Test
    fun controlsThatComeLateStillGetIt() {
        val focus = PlayerFocus()
        var isThere by mutableStateOf(false)
        stage.show(Device.Tv) {
            FocusEffects(focus, isVisible = true, offer = null, hasError = false, isTv = true, isFullscreen = true)
            Box(Modifier.semantics { contentDescription = "picture" }.focusHome(focus, onEnter = {}, onLeave = {})) {
                if (isThere) BasicText("button", Modifier.focusPlace(focus.first).focusable())
            }
        }
        stage.wait(1.seconds)
        assertEquals("picture", stage.focused)
        isThere = true
        stage.wait(1.seconds)
        assertEquals("button", stage.focused)
    }

    @Test
    fun aFilmThatComesLateChangesNothing() {
        val player = stage.play(device = Device.Tv, item = SimulatedMedia(loadsIn = 2.seconds)).player
        assertEquals("Pause", stage.focused)
        stage.wait(3.seconds)
        assertTrue(player.state.value.isPlaying)
        assertEquals("Pause", stage.focused)
    }

    @Test
    fun aFilmThatIsAlreadyThereChangesNothing() {
        val player = stage.simulation { Films.film }.player
        player.play(Films.house)
        stage.show(Device.Tv, isWindow = true) {
            if (player.state.collectAsState().value.isReady) VideoPlayer(player, Modifier.fillMaxSize())
        }
        stage.wait(1.seconds)
        assertTrue(player.state.value.isPlaying)
        assertEquals("Pause", stage.focused)
    }

    @Test
    fun upAndDownLeadToTheButtonThatPauses() {
        stage.play(device = Device.Tv)
        for (key in listOf(KEYCODE_DPAD_UP, KEYCODE_DPAD_DOWN)) {
            stage.wait(4.seconds)
            press(key)
            assertTrue(stage.controls.isVisible)
            assertEquals("Pause", stage.focused)
        }
    }

    @Test
    fun leftAndRightGoThroughTheFilmAtOnce() {
        val player = stage.play(device = Device.Tv).player
        stage.wait(4.seconds)
        player.pause()
        stage.controls.hide()
        val before = player.position()
        press(KEYCODE_DPAD_RIGHT)
        assertEquals(before + 10.seconds, player.position())
        assertTrue(stage.controls.isVisible) // a viewer sees where that is
        assertEquals("Playback position", stage.focused)
        press(KEYCODE_DPAD_RIGHT, KEYCODE_DPAD_LEFT, KEYCODE_DPAD_LEFT)
        assertEquals(before, player.position())
    }

    @Test
    fun aKeyThatIsHeldGoesOnWhenTheControlsCome() {
        val player = stage.play(device = Device.Tv).player
        stage.wait(4.seconds)
        stage.press(KEYCODE_DPAD_RIGHT, held = 5.seconds)
        assertTrue(player.position() > 1.minutes, "${player.position()}")
        stage.wait(1.seconds)
        assertEquals("Playback position", stage.focused)
        assertFalse(player.state.value.isSeeking)
    }

    @Test
    fun theMiddlePausesAndShowsIt() {
        val player = stage.play(device = Device.Tv).player
        stage.wait(4.seconds)
        press(KEYCODE_DPAD_CENTER)
        assertIs<PlaybackStatus.Paused>(player.state.value.status)
        assertTrue(stage.controls.isVisible)
        assertEquals("Play", stage.focused)
        press(KEYCODE_DPAD_CENTER)
        assertTrue(player.state.value.isPlaying)
    }

    @Test
    fun eachPressKeepsTheControls() {
        stage.play(device = Device.Tv)
        stage.wait(4.seconds)
        press(KEYCODE_DPAD_UP)
        repeat(5) {
            stage.wait(2.seconds)
            press(if (it % 2 == 0) KEYCODE_DPAD_DOWN else KEYCODE_DPAD_UP)
        }
        assertTrue(stage.controls.isVisible)
    }

    @Test
    fun whileTheControlsGoAKeyIsStillForTheButtonThatOneSees() {
        val player = stage.play(device = Device.Tv).player
        while (stage.focused != "Settings") press(KEYCODE_DPAD_RIGHT)
        rule.mainClock.autoAdvance = false
        rule.runOnUiThread { stage.controls.hide() }
        stage.wait(150.milliseconds)
        assertEquals("Settings", stage.focused)
        press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        assertTrue(player.state.value.isPlaying) // it would pause the film if the button had lost it
        assertEquals("Quality", stage.focused)
    }

    @Test
    fun whileTheControlsGoAnArrowGoesToTheNextButton() {
        val player = stage.play(device = Device.Tv).player
        while (stage.focused != "Subtitles") press(KEYCODE_DPAD_RIGHT)
        rule.mainClock.autoAdvance = false
        rule.runOnUiThread { stage.controls.hide() }
        stage.wait(150.milliseconds)
        press(KEYCODE_DPAD_RIGHT)
        stage.wait(1.seconds)
        assertEquals("Settings", stage.focused)
        assertTrue(stage.controls.isVisible)
        assertTrue(player.position() < 10.seconds, "${player.position()}")
    }

    @Test
    fun aButtonThatIsPressedKeepsTheControls() {
        var clicks = 0
        val player = stage.simulation { Films.film }.player
        player.play(Films.house)
        lateinit var controls: ControlsState
        stage.show(Device.Tv, isWindow = true) {
            VideoPlayer(
                player,
                Modifier.fillMaxSize(),
                controls = {
                    controls = it
                    PlayerControls(player, it, actions = { PlayerButton(R.drawable.xvp_next, "Mine", { clicks++ }) })
                },
            )
        }
        stage.makeSurfaces()
        stage.wait(150.milliseconds)
        while (stage.focused != "Mine") press(KEYCODE_DPAD_RIGHT)
        repeat(4) {
            stage.wait(2.seconds)
            press(KEYCODE_DPAD_CENTER)
        }
        assertEquals(4, clicks)
        assertTrue(controls.isVisible)
    }

    @Test
    fun backTwiceLeavesAlsoWhileTheControlsGo() {
        stage.play(device = Device.Tv)
        rule.mainClock.autoAdvance = false
        for (isLast in listOf(false, true)) {
            press(KEYCODE_BACK) // Android tells the player, and then the activity
            rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
            stage.wait(50.milliseconds)
            assertFalse(stage.controls.isVisible)
            assertEquals(isLast, rule.activity.isFinishing)
        }
    }

    @Test
    fun allButtonsCanBeReached() {
        stage.play(listOf(Films.house, Films.river), device = Device.Tv).player.seekTo(2.minutes)
        stage.wait(4.seconds)
        press(KEYCODE_DPAD_DOWN, KEYCODE_DPAD_DOWN)
        assertEquals("Pause", stage.focused) // what one wants most, wherever the film is
        while (stage.focused != "Previous") press(KEYCODE_DPAD_LEFT)
        val names = mutableListOf(stage.focused)
        while (names.last() != "Full screen" && names.size < 20) {
            press(KEYCODE_DPAD_RIGHT)
            names += stage.focused
        }
        val all = listOf("Previous", "Pause", "Next", "The letter", "Subtitles", "Settings", "Full screen")
        assertEquals(all, names.map { it?.replace("Exit full screen", "Full screen") })
        press(KEYCODE_DPAD_UP)
        assertEquals("Playback position", stage.focused)
    }

    @Test
    fun backHidesTheControlsBeforeItLeaves() {
        stage.play(device = Device.Tv)
        press(KEYCODE_DPAD_UP)
        goBack()
        assertFalse(stage.controls.isVisible)
        assertEquals("Show playback controls", stage.focused)
        assertFalse(rule.activity.isFinishing)
        goBack()
        assertTrue(rule.activity.isFinishing)
    }

    // The menu

    @Test
    fun theMenuTakesItAndGivesItBack() {
        val player = stage.play(device = Device.Tv).player
        while (stage.focused != "Settings") press(KEYCODE_DPAD_RIGHT)
        press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        assertEquals("Quality", stage.focused)
        press(KEYCODE_DPAD_UP, KEYCODE_DPAD_LEFT, KEYCODE_DPAD_RIGHT)
        assertEquals("Quality", stage.focused) // it stays inside
        press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        assertEquals("Auto (1080p)", stage.focused)
        press(KEYCODE_DPAD_DOWN, KEYCODE_DPAD_DOWN)
        assertEquals("720p", stage.focused)
        press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        assertEquals("v2", player.state.value.tracks.selectedVideo?.id)
        assertEquals("Settings", stage.focused)
    }

    @Test
    fun aPageBeginsWithWhatIsChosen() {
        val player = stage.play(device = Device.Tv).player
        player.selectSubtitles(Films.tracks.subtitles[2])
        while (stage.focused != "Subtitles") press(KEYCODE_DPAD_RIGHT)
        press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        assertEquals("German", stage.focused)
        goBack()
        assertEquals("Subtitles", stage.focused)
        assertTrue(stage.controls.isVisible)
    }

    @Test
    fun ofAnAdThatClosesTheMenuItIsNotLost() {
        val simulation = stage.play(device = Device.Tv)
        while (stage.focused != "Settings") press(KEYCODE_DPAD_RIGHT)
        press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        simulation.showAd(Ad("ad", index = 0, count = 1))
        stage.wait(1.seconds)
        assertEquals("Pause", stage.focused)
    }

    // What comes and goes

    @Test
    fun aButtonThatGoesAwayGivesItToTheOneThatPauses() {
        val player = stage.play(device = Device.Tv).player
        player.setMuted(true)
        rule.waitForIdle()
        while (stage.focused != "Unmute") press(KEYCODE_DPAD_RIGHT)
        press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        assertFalse(player.state.value.isMuted)
        assertEquals("Pause", stage.focused)
        press(KEYCODE_DPAD_UP)
        assertEquals("Playback position", stage.focused)
    }

    @Test
    fun onePressSkipsTheIntro() {
        val player = stage.play(device = Device.Tv).player
        stage.wait(4.seconds)
        player.seekTo(31.seconds)
        stage.wait(1.seconds)
        assertFalse(stage.controls.isVisible)
        assertEquals("Skip intro", stage.focused)
        press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        assertTrue(player.position() >= 90.seconds)
        assertEquals("Show playback controls", stage.focused)
        assertFalse(stage.controls.isVisible)
    }

    @Test
    fun arrowsStillWorkWhileTheIntroCanBeSkipped() {
        val player = stage.play(device = Device.Tv).player
        stage.wait(4.seconds)
        player.seekTo(31.seconds)
        stage.wait(1.seconds)
        assertEquals("Skip intro", stage.focused)
        press(KEYCODE_DPAD_RIGHT)
        assertTrue(player.position() in 41.seconds..44.seconds, "${player.position()}")
        assertTrue(stage.controls.isVisible)
        assertEquals("Playback position", stage.focused) // the next press goes on
    }

    @Test
    fun anOfferThatEndsGivesItBack() {
        val player = stage.play(device = Device.Tv).player
        stage.wait(4.seconds)
        player.seekTo(31.seconds)
        stage.wait(12.seconds)
        rule.onNodeWithText("Skip intro").assertDoesNotExist()
        assertEquals("Show playback controls", stage.focused)
        press(KEYCODE_DPAD_UP)
        assertEquals("Pause", stage.focused)
    }

    @Test
    fun anAdHasNothingElseToPress() {
        val simulation = stage.play(device = Device.Tv)
        simulation.showAd(Ad("ad", index = 0, count = 1, canSkip = true))
        stage.wait(1.seconds)
        assertEquals("Skip ad", stage.focused)
        press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        assertNull(simulation.player.state.value.ad)
        assertTrue(stage.focused in setOf("Pause", "Show playback controls"), stage.focused)
    }

    @Test
    fun aFailureLeadsToTheButtonThatHelps() {
        val simulation = stage.play(device = Device.Tv)
        stage.wait(4.seconds)
        simulation.fail(XvpException.Network())
        stage.wait(1.seconds)
        assertEquals("Try again", stage.focused)
        press(KEYCODE_DPAD_DOWN) // and the rest is still there
        press(KEYCODE_DPAD_UP)
        assertEquals("Try again", stage.focused)
        press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        assertTrue(simulation.player.state.value.isPlaying)
        assertEquals("Pause", stage.focused)
    }

    @Test
    fun whatCannotBeTriedAgainStillHasIt() {
        val simulation = stage.play(device = Device.Tv)
        simulation.fail(XvpException.Unsupported())
        stage.wait(1.seconds)
        assertEquals("Play", stage.focused)
    }

    @Test
    fun theNextItemTakesOver() {
        val simulation = stage.play(listOf(Films.house, Films.river), device = Device.Tv)
        press(KEYCODE_DPAD_RIGHT)
        assertEquals("Next", stage.focused)
        press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        assertEquals(1, simulation.player.state.value.queue.index)
        assertEquals("Pause", stage.focused) // the button cannot be pressed any more
    }

    // The rest of the app

    @Test
    fun whatComesBackByItselfIsNotLost() {
        val focus = PlayerFocus()
        val below = FocusRequester()
        var isThere by mutableStateOf(true)
        stage.show(Device.Tv) {
            FocusEffects(focus, isVisible = true, offer = null, hasError = false, isTv = true, isFullscreen = false)
            Column {
                val home = Modifier.semantics { contentDescription = "picture" }
                Box(home.focusHome(focus, onEnter = {}, onLeave = {})) {
                    if (isThere) BasicText("button", Modifier.focusPlace(focus.first).focusable())
                }
                BasicText("Below", Modifier.focusRequester(below).focusable())
            }
        }
        rule.runOnIdle { focus.first.takeNow() }
        stage.wait(1.seconds)
        assertEquals("button", stage.focused)
        rule.runOnIdle {
            isThere = false
            Snapshot.sendApplyNotifications()
        }
        rule.mainClock.advanceTimeByFrame()
        rule.runOnIdle {
            focus.picture.takeNow()
            below.requestFocus() // the app wants it now
        }
        stage.wait(1.seconds)
        assertEquals("Below", stage.focused)
    }

    @Test
    fun aPlayerAmongOtherThingsDoesNotTakeIt() {
        val simulation = stage.simulation()
        simulation.player.play(Films.house)
        stage.show(Device.Tv) {
            Column {
                Box(Modifier.fillMaxWidth().height(60.dp).clickable {}) { BasicText("Above") }
                VideoPlayer(simulation.player, Modifier.fillMaxWidth().height(400.dp))
                Box(Modifier.fillMaxWidth().height(60.dp).clickable {}) { BasicText("Below") }
            }
        }
        stage.wait(5.seconds)
        assertEquals("Above", stage.focused)
        simulation.fail(XvpException.Network())
        stage.wait(1.seconds)
        assertEquals("Above", stage.focused)
        simulation.player.play()
        stage.wait(5.seconds)

        press(KEYCODE_DPAD_DOWN)
        assertEquals("Pause", stage.focused) // and not only the picture
        press(KEYCODE_DPAD_DOWN)
        assertEquals("Below", stage.focused)
        stage.wait(5.seconds)
        assertEquals("Below", stage.focused)
        rule.onNodeWithText("Below").assertIsDisplayed()
        assertTrue(simulation.player.position() < 20.seconds)
        press(KEYCODE_DPAD_UP)
        assertTrue(stage.focused != "Below" && stage.focused != null)
    }
}
