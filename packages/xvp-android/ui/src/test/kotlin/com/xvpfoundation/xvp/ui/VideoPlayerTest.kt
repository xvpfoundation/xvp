package com.xvpfoundation.xvp.ui

import android.app.PictureInPictureParams
import android.content.pm.PackageManager
import android.view.SurfaceView
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertHeightIsEqualTo
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertWidthIsEqualTo
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.VideoSize
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.math.abs
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class VideoPlayerTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    private val isKeptOn
        get() = rule.runOnIdle { stage.views.any { it.keepScreenOn } }

    private fun film(item: SimulatedMedia = Films.film): XvpPlayer =
        stage.simulation { item }.player.also { it.open(Films.river) }

    // Its size

    /** The size of a player with [modifier], before and after it knows that the film is 4 to 3. */
    private fun assertSizes(modifier: Modifier, before: DpSize, after: DpSize) {
        val player = stage.simulation { SimulatedMedia(videoSize = VideoSize(640, 480)) }.player
        stage.show {
            Box(Modifier.verticalScroll(ScrollState(0)).horizontalScroll(ScrollState(0))) {
                VideoPlayer(player, modifier.testTag("player"))
            }
        }
        assertSize(before)
        player.open(Films.river)
        stage.wait(1.seconds)
        assertSize(after)
    }

    private fun assertSize(size: DpSize) {
        rule.onNodeWithTag("player").assertWidthIsEqualTo(size.width).assertHeightIsEqualTo(size.height)
    }

    @Test
    fun aSideThatIsOpenFollowsFromTheFilm() =
        assertSizes(Modifier.width(320.dp), DpSize(320.dp, 180.dp), DpSize(320.dp, 240.dp))

    @Test
    fun theWidthCanBeOpenToo() = assertSizes(Modifier.height(180.dp), DpSize(320.dp, 180.dp), DpSize(240.dp, 180.dp))

    @Test
    fun withoutAnyLimitItHasAUsualWidth() = assertSizes(Modifier, DpSize(320.dp, 180.dp), DpSize(320.dp, 240.dp))

    @Test
    fun whoGivesBothSidesGetsThem() =
        assertSizes(Modifier.size(300.dp, 300.dp), DpSize(300.dp, 300.dp), DpSize(300.dp, 300.dp))

    @Test
    fun theFilmFitsFillsOrStretches() {
        val player = film(SimulatedMedia(videoSize = VideoSize(640, 480)))
        var scale by mutableStateOf(ContentScale.Fit)
        stage.show { VideoPlayer(player, Modifier.size(320.dp, 180.dp), contentScale = scale) {} }
        stage.wait(1.seconds)
        fun picture(): DpSize {
            val view = rule.runOnIdle { stage.views.filterIsInstance<SurfaceView>().single() }
            return with(rule.density) { DpSize(view.width.toDp(), view.height.toDp()) }
        }
        assertClose(DpSize(240.dp, 180.dp), picture())
        scale = ContentScale.Crop
        assertClose(DpSize(320.dp, 240.dp), picture())
        scale = ContentScale.FillBounds
        assertClose(DpSize(320.dp, 180.dp), picture())
    }

    private fun assertClose(expected: DpSize, actual: DpSize) {
        val isClose = abs((expected.width - actual.width).value) < 1 && abs((expected.height - actual.height).value) < 1
        assertTrue(isClose, "expected $expected, was $actual")
    }

    // What is on it

    @Test
    fun aPosterCoversItUntilTheFirstPicture() {
        val player = film(SimulatedMedia(loadsIn = 5.seconds))
        stage.show { VideoPlayer(player, Modifier.fillMaxWidth(), poster = { BasicText("poster") }) {} }
        stage.wait(4.seconds)
        rule.onNodeWithText("poster").assertIsDisplayed()
        rule.mainClock.autoAdvance = false
        stage.wait(1.seconds + 100.milliseconds)
        rule.onNodeWithText("poster").assertExists() // it goes slowly
        stage.wait(1.seconds)
        rule.onNodeWithText("poster").assertDoesNotExist()
        player.seekTo(5.minutes)
        stage.wait(1.seconds)
        rule.onNodeWithText("poster").assertDoesNotExist()
    }

    @Test
    fun noPosterComesBetweenTwoFilms() {
        val simulation = stage.simulation { SimulatedMedia(20.seconds, if (it.id == "b") 25.seconds else 0.seconds) }
        val player = simulation.player
        player.play(listOf(Media("a"), Media("b")))
        stage.show { VideoPlayer(player, Modifier.fillMaxWidth(), poster = { BasicText("poster") }) {} }
        while (player.state.value.media?.id != "b") stage.wait(100.milliseconds)
        assertFalse(player.state.value.isReady)
        rule.onNodeWithText("poster").assertDoesNotExist()
        stage.wait(1.seconds)
        rule.onNodeWithText("poster").assertIsDisplayed()
    }

    @Test
    fun soundAloneKeepsItsPoster() {
        val player = film(SimulatedMedia(videoSize = null))
        stage.show { VideoPlayer(player, Modifier.fillMaxWidth(), poster = { BasicText("poster") }) {} }
        player.play()
        stage.wait(1.minutes)
        rule.onNodeWithText("poster").assertIsDisplayed()
    }

    @Test
    fun anAppCanBringItsOwnParts() {
        val player = film()
        var controls: ControlsState? = null
        stage.show {
            VideoPlayer(
                player = player,
                modifier = Modifier.fillMaxWidth(),
                subtitles = { BasicText("words") },
                controls = {
                    controls = it
                    BasicText(if (it.isVisible) "buttons" else "none")
                },
            )
        }
        stage.wait(1.seconds)
        rule.onNodeWithText("words").assertIsDisplayed()
        rule.onNodeWithText("buttons").assertIsDisplayed()
        stage.button(R.string.xvp_play).assertDoesNotExist()
        player.play()
        stage.wait(4.seconds)
        rule.onNodeWithText("none").assertIsDisplayed()
        rule.runOnIdle { checkNotNull(controls).show() }
        rule.onNodeWithText("buttons").assertIsDisplayed()
    }

    @Test
    fun anotherPlayerCanTakeItsPlace() {
        val (one, two) = List(2) { film() }
        var player by mutableStateOf(one)
        stage.show { VideoPlayer(player, Modifier.fillMaxWidth()) }
        stage.wait(1.seconds)
        stage.makeSurfaces()
        stage.button(R.string.xvp_play).assertIsDisplayed()
        two.play()
        player = two
        stage.wait(1.seconds)
        stage.button(R.string.xvp_pause).assertIsDisplayed()
        stage.wait(4.seconds)
        stage.button(R.string.xvp_show_controls).assertExists()
        assertEquals(1, stage.views.filterIsInstance<SurfaceView>().count())
    }

    // The device

    @Test
    fun theScreenStaysOnWhileAFilmPlays() {
        val player = film()
        stage.show { VideoPlayer(player, Modifier.fillMaxWidth()) }
        stage.wait(1.seconds)
        assertFalse(isKeptOn)
        player.play()
        stage.wait(1.seconds)
        assertTrue(isKeptOn)
        player.pause()
        stage.wait(1.seconds)
        assertFalse(isKeptOn)
    }

    @Test
    fun soundAloneLetsTheScreenGoOff() {
        val player = film(SimulatedMedia(videoSize = null))
        stage.show { VideoPlayer(player, Modifier.fillMaxWidth()) }
        player.play()
        stage.wait(1.seconds)
        assertFalse(isKeptOn)
    }

    @Test
    fun theSmallWindowHasNoButtons() {
        shadowOf(rule.activity.packageManager).setSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE, true)
        val player = film()
        stage.show { VideoPlayer(player, Modifier.fillMaxSize()) }
        stage.wait(1.seconds)
        stage.button(R.string.xvp_play).assertIsDisplayed()
        rule.runOnUiThread {
            val _ = rule.activity.enterPictureInPictureMode(PictureInPictureParams.Builder().build())
            rule.activity.onPictureInPictureModeChanged(true, rule.activity.resources.configuration)
        }
        rule.waitForIdle()
        stage.button(R.string.xvp_play).assertDoesNotExist()
        rule.runOnUiThread {
            rule.activity.onPictureInPictureModeChanged(false, rule.activity.resources.configuration)
        }
        rule.waitForIdle()
        stage.button(R.string.xvp_play).assertIsDisplayed()
    }

    // The end

    @Test
    fun whateverHappensItCanBeClosed() {
        val states =
            listOf<Stage.(PlayerSimulation) -> Unit>(
                { it.player.play() },
                { it.player.pause() },
                { it.player.seekTo(1.minutes) },
                {
                    it.stall()
                    wait(11.seconds)
                },
                { it.disconnect() },
                { it.interrupt() },
                { it.fail(XvpException.Network()) },
                { it.player.seekTo(10.minutes) },
            )
        var player by mutableStateOf<XvpPlayer?>(null)
        stage.show { player?.let { VideoPlayer(it, Modifier.fillMaxWidth()) } }
        for (reach in states) {
            val simulation = stage.simulation()
            player = simulation.player
            simulation.player.play(Films.house)
            stage.wait(1.seconds)
            stage.makeSurfaces()
            stage.reach(simulation)
            stage.wait(1.seconds)
            simulation.player.close()
            stage.wait(1.seconds)
            stage.button(R.string.xvp_pause).assertDoesNotExist()
            assertFalse(isKeptOn)
        }
    }
}
