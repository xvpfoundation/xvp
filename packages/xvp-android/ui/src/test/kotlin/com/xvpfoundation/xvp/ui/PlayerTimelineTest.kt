package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.SemanticsActions.SetProgress
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertRangeInfoEquals
import androidx.compose.ui.test.click
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.percentOffset
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class PlayerTimelineTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule
    private lateinit var timeline: TimelineState

    /** The bar alone, for a film of ten minutes that is paused. */
    private fun show(
        item: SimulatedMedia = Films.film,
        media: Media = Films.river,
        language: String = "en",
        colors: PlayerColors = PlayerColors(),
    ): XvpPlayer {
        val player = stage.simulation { item }.player
        player.open(media)
        stage.show(language = language) {
            timeline = rememberTimelineState(player)
            PlayerTimeline(timeline, Modifier.padding(horizontal = 11.dp), colors)
        }
        stage.wait(1.seconds)
        return player
    }

    private val bar
        get() = stage.button(R.string.xvp_position)

    /** The line itself is a little shorter than the bar, so that a finger can also start beside it. */
    private fun TouchInjectionScope.at(fraction: Float) =
        percentOffset(0f, 0.5f).run { copy(x = 9.dp.toPx() + (width - 18.dp.toPx()) * fraction) }

    // Fingers

    @Test
    fun aTapGoesThere() {
        val player = show()
        bar.performTouchInput { click(at(0.25f)) }
        rule.waitForIdle()
        assertEquals(150.seconds, stage.position(player))
        bar.performTouchInput { click(percentOffset(0.99f, 0.5f)) }
        rule.waitForIdle()
        assertEquals(10.minutes, stage.position(player))
    }

    @Test
    fun aFingerScrubsAndTheFilmFollowsAtTheEnd() {
        val player = show()
        bar.performTouchInput {
            down(at(0.1f))
            moveTo(at(0.4f))
        }
        rule.waitForIdle()
        assertTrue(timeline.isScrubbing)
        assertEquals(4.minutes, timeline.time)
        assertEquals(Duration.ZERO, stage.position(player))
        bar.performTouchInput {
            moveTo(at(0.3f))
            up()
        }
        rule.waitForIdle()
        assertFalse(timeline.isScrubbing)
        assertEquals(3.minutes, stage.position(player))
    }

    @Test
    fun oneFeelsWhereAChapterBegins() {
        val _ = show()
        bar.performTouchInput {
            down(at(0.1f))
            moveTo(at(0.15f))
            moveTo(at(0.25f)) // the second chapter
            moveTo(at(0.3f))
            moveTo(at(0.55f)) // the third one
            moveTo(at(0.45f)) // and back
            up()
        }
        rule.waitForIdle()
        assertEquals(List(3) { HapticFeedbackType.SegmentTick }, stage.felt)
    }

    @Test
    fun inArabicTheStartIsStillAtTheLeft() {
        val player = show(language = "ar")
        bar.performTouchInput { click(at(0.25f)) }
        rule.waitForIdle()
        assertEquals(150.seconds, stage.position(player))
    }

    @Test
    fun aListThatScrollsTakesTheFingerAndNothingHappens() {
        val player = stage.simulation().player
        player.open(Films.river)
        val scroll = ScrollState(0)
        stage.show {
            timeline = rememberTimelineState(player)
            Column(Modifier.verticalScroll(scroll)) {
                PlayerTimeline(timeline, Modifier.padding(top = 300.dp, bottom = 2000.dp))
            }
        }
        stage.wait(1.seconds)
        bar.performTouchInput {
            down(at(0.5f))
            repeat(10) { moveBy(percentOffset(0f, -0.1f)) }
            up()
        }
        rule.waitForIdle()
        assertTrue(scroll.value > 0)
        assertFalse(timeline.isScrubbing)
        assertEquals(Duration.ZERO, stage.position(player))
    }

    @Test
    fun aPagerThatGoesSidewaysDoesNotTakeIt() {
        val player = stage.simulation().player
        player.open(Films.river)
        val scroll = ScrollState(0)
        stage.show {
            timeline = rememberTimelineState(player)
            Row(Modifier.horizontalScroll(scroll)) {
                PlayerTimeline(timeline, Modifier.width(300.dp).padding(end = 10.dp))
                PlayerTimeline(timeline, Modifier.width(600.dp))
            }
        }
        stage.wait(1.seconds)
        rule.onNodeWithTag(Stage.TAG).performTouchInput {
            down(percentOffset(0.6f, 0.02f))
            repeat(10) { moveBy(percentOffset(-0.04f, 0f)) }
            up()
        }
        rule.waitForIdle()
        assertEquals(0, scroll.value)
        assertTrue(player.position() > Duration.ZERO)
    }

    // Screen readers

    @Test
    fun aScreenReaderFindsASliderWithSteps() {
        val player = show()
        player.seekTo(3.minutes)
        stage.wait(1.seconds)
        bar.assertRangeInfoEquals(ProgressBarRangeInfo(18f, 0f..60f, 59))
        assertEquals("3 minutes of 10 minutes", spoken())
        bar.performSemanticsAction(SetProgress) { val _ = it(19f) }
        stage.wait(1.seconds)
        assertEquals(190.seconds, stage.position(player))
        assertEquals("3 minutes, 10 seconds of 10 minutes", spoken())
    }

    @Test
    fun itDoesNotSpeakEachSecond() {
        val player = show()
        player.play()
        val heard = mutableListOf(spoken())
        repeat(30) {
            stage.wait(1.seconds)
            if (spoken() != heard.last()) heard += spoken()
        }
        val times = heard.map { it?.substringBefore(" of") }
        assertEquals(listOf("0 seconds", "10 seconds", "20 seconds", "30 seconds"), times)
    }

    @Test
    fun forAScreenReaderALiveStreamCountsBackFromNow() {
        val player = show(SimulatedMedia(duration = null))
        player.seekToLive()
        stage.wait(1.seconds)
        assertEquals("LIVE", spoken())
        player.seekBy((-5).minutes)
        stage.wait(1.seconds)
        assertTrue(checkNotNull(spoken()).startsWith("-5 minutes"), spoken())
    }

    private fun spoken() = bar.fetchSemanticsNode().config.getOrNull(SemanticsProperties.StateDescription)

    @Test
    fun withoutMediaItCannotBeUsed() {
        val player = show(SimulatedMedia(loadsIn = 1.minutes))
        bar.assertIsNotEnabled().performTouchInput { click(at(0.5f)) }
        stage.wait(2.minutes)
        assertEquals(Duration.ZERO, stage.position(player))
        bar.assertHeightIsAtLeast(48.dp)
    }

    // What one sees

    @Test
    fun itHasColorsForWhatWasPlayedAndWhatIsLoaded() {
        val colors = PlayerColors(content = Color.Blue, accent = Color.Red)
        val player = show(SimulatedMedia(duration = 1.minutes), colors = colors)
        player.seekTo(30.seconds)
        val _ = picture() // it only looks for news while somebody looks at it
        stage.wait(2.seconds)
        val line = picture()
        assertEquals(Color.Red.toArgb(), line(0.1f))
        assertEquals(Color.Red.toArgb(), line(0.49f))
        assertTrue(blue(line(0.6f)) > blue(line(0.9f)) + 30) // 10 of 60 seconds are loaded ahead
        assertTrue(blue(line(0.9f)) > 0)
    }

    @Test
    fun chaptersAndMarkersHaveGaps() {
        val _ = show(media = Films.house, colors = PlayerColors(content = Color.Black, accent = Color.Black))
        val line = picture()
        val white = Color.White.toArgb()
        for (gap in listOf(30, 90, 120, 300)) assertEquals(white, line(gap / 600f), "at $gap s")
        for (part in listOf(60, 105, 200, 400)) assertTrue(line(part / 600f) != white, "at $part s")
    }

    private fun blue(color: Int): Int = 255 - android.graphics.Color.red(color)

    /** What color the line has at a place from 0 to 1. */
    private fun picture(): (Float) -> Int {
        val picture = stage.picture()
        val line = with(rule.density) { bar.fetchSemanticsNode().boundsInRoot.deflate(9.dp.toPx()) }
        return { picture.getPixel((line.left + line.width * it).toInt(), line.center.y.toInt()) }
    }
}
