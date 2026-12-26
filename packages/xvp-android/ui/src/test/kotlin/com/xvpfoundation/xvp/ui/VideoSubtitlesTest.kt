package com.xvpfoundation.xvp.ui

import android.view.accessibility.CaptioningManager
import android.view.accessibility.CaptioningManager.CaptionStyle
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.SemanticsActions.OnClick
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher.Companion.keyIsDefined
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.Cue
import com.xvpfoundation.xvp.SubtitleEdge
import com.xvpfoundation.xvp.SubtitleStyle
import com.xvpfoundation.xvp.VideoSize
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.test.SimulatedMedia
import com.xvpfoundation.xvp.ui.Stage.Device
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class VideoSubtitlesTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    /** Nothing else on the stage has this color. */
    private val style = SubtitleStyle(backgroundColor = GREEN)

    /** Where the words are, in pixels. Null if there are none. */
    private fun words(): Rect? {
        val picture = stage.picture()
        val pixels = IntArray(picture.width * picture.height)
        picture.getPixels(pixels, 0, picture.width, 0, 0, picture.width, picture.height)
        val places = pixels.indices.filter { pixels[it] == GREEN }
        if (places.isEmpty()) return null
        val columns = places.map { it % picture.width }
        return Rect(
            left = columns.min().toFloat(),
            top = (places.first() / picture.width).toFloat(),
            right = columns.max() + 1f,
            bottom = places.last() / picture.width + 1f,
        )
    }

    private fun speak(simulation: PlayerSimulation, vararg words: String) {
        simulation.showCues(words.map { Cue(it, 0.seconds, 10.minutes) })
        stage.wait(1.seconds)
    }

    private fun play(device: Device, fontScale: Float = 1f): PlayerSimulation {
        val simulation = stage.simulation { Films.film }
        val player = simulation.player
        player.play(Films.river)
        stage.show(device, fontScale = fontScale) {
            VideoPlayer(
                player = player,
                modifier = if (device == Device.Phone) Modifier.fillMaxWidth() else Modifier.fillMaxSize(),
                subtitles = { VideoSubtitles(player, Modifier.matchParentSize(), style) },
            )
        }
        stage.wait(1.seconds)
        player.selectSubtitles(Films.tracks.subtitles.first())
        speak(simulation, "Do you remember the house at the river?\nI never went back.")
        return simulation
    }

    private fun assertKeepsOff(device: Device, fontScale: Float = 1f) {
        val simulation = play(device, fontScale)
        simulation.player.pause()
        stage.wait(1.seconds)
        val moved = assertNotNull(words())
        val picture = stage.button(R.string.xvp_hide_controls).fetchSemanticsNode().boundsInRoot
        val buttons = rule.onAllNodes(hasClickAction()).fetchSemanticsNodes().map { it.boundsInRoot } - picture
        val bar = stage.button(R.string.xvp_position).fetchSemanticsNode().boundsInRoot
        assertTrue(buttons.size >= 4)
        for (button in buttons + bar) assertFalse(moved.overlaps(button), "$moved on $button")
        simulation.player.play()
        stage.wait(4.seconds)
        val alone = assertNotNull(words())
        assertTrue(alone.bottom >= moved.bottom, "$alone $moved")
        assertTrue(alone.bottom < picture.height * 0.95f)
    }

    @Test fun onAPhoneTheyKeepOffTheControls() = assertKeepsOff(Device.Phone)

    @Test fun onItsSideToo() = assertKeepsOff(Device.PhoneOnItsSide)

    @Test fun onATabletToo() = assertKeepsOff(Device.Tablet)

    @Test fun onATvToo() = assertKeepsOff(Device.Tv)

    @Test fun withLargeTextToo() = assertKeepsOff(Device.Tablet, fontScale = 2f)

    @Test
    fun theyMoveSlowlyWhenTheControlsCome() {
        val _ = play(Device.Phone)
        stage.wait(4.seconds)
        val alone = assertNotNull(words())
        rule.mainClock.autoAdvance = false
        stage.button(R.string.xvp_show_controls).performSemanticsAction(OnClick)
        stage.wait(32.milliseconds)
        assertEquals(alone, words())
        stage.wait(125.milliseconds)
        val between = assertNotNull(words())
        stage.wait(1.seconds)
        val moved = assertNotNull(words())
        assertTrue(moved.bottom < between.bottom && between.bottom < alone.bottom, "$moved $between $alone")
    }

    @Test
    fun theyFollowThePlayer() {
        val simulation = play(Device.Tablet)
        speak(simulation)
        assertNull(words())
        speak(simulation, "Hello")
        val short = assertNotNull(words())
        speak(simulation, "Hello, is anybody there?")
        assertTrue(assertNotNull(words()).width > short.width * 2)
        simulation.player.close()
        stage.wait(1.seconds)
        assertNull(words())
    }

    @Test
    fun aScreenReaderFindsThemAndDoesNotTalkOverTheFilm() {
        val simulation = play(Device.Tablet)
        speak(simulation, "Hello", "[music]")
        rule.onNodeWithText("Hello\n[music]").assert(!keyIsDefined(SemanticsProperties.LiveRegion))
    }

    @Test
    fun theyStayInAFilmThatIsCut() {
        val simulation = stage.simulation { SimulatedMedia(videoSize = VideoSize(640, 480)) }
        simulation.player.play(Films.river)
        var scale by mutableStateOf(ContentScale.Crop)
        stage.show {
            VideoPlayer(
                player = simulation.player,
                modifier = Modifier.size(320.dp, 180.dp),
                contentScale = scale,
                subtitles = { VideoSubtitles(simulation.player, Modifier.matchParentSize(), style) },
                controls = {},
            )
        }
        stage.wait(1.seconds)
        speak(simulation, "Do you remember the house at the river, and the boat that we had?")
        val cut = assertNotNull(words())
        assertTrue(cut.bottom < with(rule.density) { 176.dp.toPx() }, "$cut")
        scale = ContentScale.Fit
        stage.wait(1.seconds)
        assertTrue(assertNotNull(words()).width < cut.width, "${words()}") // there is less room in a line
    }

    @Test
    fun anAppCanShowThemAnywhere() {
        val simulation = stage.simulation()
        simulation.player.open(Films.river)
        stage.show { VideoSubtitles(simulation.player, Modifier.size(320.dp, 180.dp), style) }
        speak(simulation, "Hello")
        val place = assertNotNull(words())
        val middle = with(rule.density) { 160.dp.toPx() }
        assertEquals(middle, place.center.x, absoluteTolerance = 2f)
    }

    @Test
    fun theyLookAsTheViewerLikes() {
        val settings = shadowOf(rule.activity.getSystemService(CaptioningManager::class.java))
        var style: SubtitleStyle? = null
        stage.show { style = rememberSubtitleStyle() }
        assertEquals(SubtitleStyle(), rule.runOnIdle { style })
        rule.runOnUiThread { settings.setFontScale(2f) }
        rule.waitForIdle()
        assertEquals(2f, rule.runOnIdle { style }?.scale)
        rule.runOnUiThread {
            settings.setUserStyle(0xFFFFFF00.toInt(), 0, CaptionStyle.EDGE_TYPE_OUTLINE, 0, 0, null)
        }
        rule.waitForIdle()
        assertEquals(0xFFFFFF00.toInt(), rule.runOnIdle { style }?.textColor)
        assertEquals(SubtitleEdge.Outline, rule.runOnIdle { style }?.edge)
    }

    private companion object {
        const val GREEN = 0xFF00FF00.toInt()
    }
}
