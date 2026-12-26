package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.MutableWindowInsets
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composer
import androidx.compose.runtime.CompositionTracer
import androidx.compose.runtime.InternalComposeTracingApi
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Recomposer
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.percentOffset
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.Cue
import com.xvpfoundation.xvp.test.SimulatedMedia
import com.xvpfoundation.xvp.ui.Stage.Device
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

/** Counts how often Compose changes something. A film moves all the time, and nothing may move with it. */
@RunWith(RobolectricTestRunner::class)
class SmoothnessTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    private fun changesDuring(work: () -> Unit): Long {
        rule.waitForIdle()
        val recomposer = Recomposer.runningRecomposers.value.single()
        val before = recomposer.changeCount
        work()
        rule.waitForIdle()
        return recomposer.changeCount - before
    }

    /** All of our functions that Compose calls again. [changesDuring] counts only how often it calls any. */
    @OptIn(InternalComposeTracingApi::class)
    private fun composedDuring(work: () -> Unit): Set<String> {
        val names = mutableSetOf<String>()
        val tracer =
            object : CompositionTracer {
                override fun traceEventStart(key: Int, dirty1: Int, dirty2: Int, info: String) {
                    if (!info.startsWith("com.xvpfoundation")) return
                    names += info.substringBefore(" (").substringAfterLast(".")
                }

                override fun traceEventEnd() = Unit

                override fun isTraceInProgress() = true
            }
        rule.waitForIdle()
        Composer.setTracer(tracer)
        try {
            work()
            rule.waitForIdle()
        } finally {
            Composer.setTracer(null)
        }
        return names
    }

    @Test
    fun aFilmChangesNothing() {
        val player = stage.play(device = Device.Tablet).player
        player.seekTo(3.minutes)
        stage.wait(5.seconds)
        assertFalse(stage.controls.isVisible)
        assertEquals(0, changesDuring { stage.wait(30.seconds) })
        assertTrue(player.position() > 3.minutes + 30.seconds)
    }

    @Test
    fun withControlsOnlyTheTimeChanges() {
        val player = stage.simulation().player
        player.play(Films.river)
        stage.show(Device.Tablet) {
            VideoPlayer(player) { controls ->
                LaunchedEffect(controls) { controls.hold() }
                PlayerControls(player, controls, Modifier.matchParentSize())
            }
        }
        stage.wait(5.seconds)
        var changes = 0L
        val composed = composedDuring { changes = changesDuring { stage.wait(30.seconds) } }
        assertTrue(changes in 29..31, "$changes")
        assertEquals(setOf("Clock", "PlayerText"), composed)
    }

    @Test
    fun wordsChangeNothing() {
        val simulation = stage.play(device = Device.Tablet)
        simulation.player.seekTo(3.minutes)
        stage.wait(5.seconds)
        val changes = changesDuring {
            repeat(10) {
                simulation.showCues(listOf(Cue("Word $it", 0.seconds, 10.minutes)))
                stage.wait(1.seconds)
            }
        }
        assertEquals(0, changes)
    }

    @Test
    fun aFingerOnTheTimelineChangesOnlyTheTime() {
        val _ = stage.play(item = SimulatedMedia(duration = 100.minutes), items = listOf(Films.river))
        val bar = stage.button(R.string.xvp_position)
        bar.performTouchInput {
            down(percentOffset(0.2f, 0.5f))
            moveTo(percentOffset(0.3f, 0.5f))
        }
        stage.wait(1.seconds)
        // Twenty steps that are too small for another second.
        val changes = changesDuring {
            repeat(20) { step ->
                bar.performTouchInput { moveTo(percentOffset(0.3f, 0.5f + step / 100f)) }
                stage.wait(16.milliseconds)
            }
        }
        assertTrue(changes <= 1, "$changes")
        bar.performTouchInput { up() }
    }

    @Test
    fun aBarOfTheAppChangesNothing() {
        val player = stage.simulation().player
        player.play(Films.river)
        stage.show {
            val timeline = rememberTimelineState(player)
            Box(
                Modifier.fillMaxWidth().height(4.dp).drawBehind {
                    drawRect(Color.Red, size = Size(size.width * timeline.fraction, size.height))
                }
            )
        }
        stage.wait(1.seconds)
        assertEquals(0, changesDuring { stage.wait(30.seconds) })
    }

    @Test
    fun theVolumeUnderAFingerChangesNothing() {
        val _ = stage.play(input = PlayerInput(swipes = true))
        rule.runOnIdle { stage.controls.hide() }
        stage.wait(1.seconds)
        val picture = stage.button(R.string.xvp_show_controls)
        picture.performTouchInput {
            down(percentOffset(0.8f, 0.9f))
            repeat(4) { moveBy(percentOffset(0f, -0.05f)) }
        }
        stage.wait(300.milliseconds)
        val changes = changesDuring {
            repeat(20) {
                picture.performTouchInput { moveBy(percentOffset(0f, -0.01f)) }
                stage.wait(16.milliseconds)
            }
        }
        assertEquals(0, changes)
        picture.performTouchInput { up() }
    }

    @OptIn(ExperimentalLayoutApi::class)
    @Test
    fun aBarOfTheSystemThatSlidesInMovesTheControlsWithoutComposingThem() {
        val player = stage.simulation { Films.film }.player
        player.open(Films.house)
        val bars = MutableWindowInsets()
        rule.setContent {
            VideoPlayer(
                player,
                Modifier.fillMaxSize(),
                controls = { PlayerControls(player, it, windowInsets = bars, navigation = { Title() }) },
            )
        }
        stage.wait(1.seconds)
        val title = rule.onNodeWithText("The house at the river")
        val before = title.getBoundsInRoot().top
        val changes = changesDuring {
            for (height in 1..20) {
                rule.runOnIdle { bars.insets = WindowInsets(top = height, bottom = height) }
                stage.wait(16.milliseconds)
            }
        }
        assertEquals(20f, with(rule.density) { (title.getBoundsInRoot().top - before).toPx() }, 1f)
        assertEquals(0, changes)
    }

    @Composable private fun Title() = BasicText("Back")

    @Test
    fun aTapChangesOnlyWhatItShows() {
        val _ = stage.play()
        stage.wait(5.seconds)
        val changes = changesDuring {
            stage.button(R.string.xvp_show_controls).performTouchInput { click(percentOffset(0.5f, 0.2f)) }
            stage.wait(500.milliseconds)
        }
        assertTrue(changes < 10, "$changes")
    }
}
