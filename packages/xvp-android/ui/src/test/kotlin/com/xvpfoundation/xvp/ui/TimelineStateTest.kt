package com.xvpfoundation.xvp.ui

import android.content.Context
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.snapshots.Snapshot
import androidx.test.core.app.ApplicationProvider
import com.xvpfoundation.xvp.Ad
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.Progress
import com.xvpfoundation.xvp.Repeat
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class TimelineStateTest {
    private val context: Context = ApplicationProvider.getApplicationContext()

    /** With a film that plays. */
    private fun test(
        media: Media = Films.house,
        item: SimulatedMedia = Films.film,
        test: suspend Follower.() -> Unit,
    ) = runTest {
        val simulation = PlayerSimulation(this) { item }
        val timeline = TimelineState(simulation.player)
        backgroundScope.launch { timeline.follow() }
        simulation.player.play(media)
        simulation.player.awaitReady()
        wait(Duration.ZERO)
        Follower(this, simulation, timeline).test()
    }

    private class Follower(val scope: TestScope, val simulation: PlayerSimulation, val timeline: TimelineState) {
        val player = simulation.player

        fun wait(time: Duration) = scope.wait(time)
    }

    @Test
    fun itSaysWholeSecondsAndTheExactPlace() = test {
        wait(61.seconds + 500.milliseconds)
        assertEquals(61.seconds, timeline.time)
        assertEquals(Duration.ZERO..10.minutes, timeline.range)
        assertEquals(61.5f / 600, timeline.fraction, absoluteTolerance = 0.001f)
        assertEquals(71.5f / 600, timeline.bufferedFraction, absoluteTolerance = 0.002f)
        assertNull(timeline.behindLive)
    }

    @Test
    fun aFingerMovesTheTimeAndNotTheFilm() = test {
        timeline.scrub(0.5f)
        assertTrue(timeline.isScrubbing)
        assertEquals(5.minutes, timeline.time)
        assertEquals(0.5f, timeline.fraction)
        assertEquals("Night on the river", timeline.chapter?.title)
        wait(5.seconds)
        assertEquals(5.minutes, timeline.time)
        assertEquals(5.seconds, player.position())

        timeline.finish()
        assertFalse(timeline.isScrubbing)
        assertEquals(5.minutes, player.position())
        assertEquals(5.minutes, timeline.time)
        assertEquals(0.5f, timeline.fraction)
    }

    @Test
    fun aFingerThatSomethingElseTakesChangesNothing() = test {
        wait(5.seconds)
        timeline.scrub(2f)
        assertEquals(10.minutes, timeline.time)
        timeline.cancel()
        assertEquals(5.seconds, player.position())
        assertEquals(5.seconds, timeline.time)
        timeline.finish()
        assertEquals(5.seconds, player.position())
    }

    @Test
    fun chapterAndMarkerAreThoseOfThePlace() = test {
        assertEquals("Arrival", timeline.chapter?.title)
        assertNull(timeline.marker)
        player.seekTo(30.seconds)
        wait(1.seconds)
        assertEquals(Films.house.markers.single(), timeline.marker)
        player.seekTo(2.minutes)
        wait(1.seconds)
        assertEquals("The letter", timeline.chapter?.title)
        assertNull(timeline.marker)
        assertEquals(listOf(0, 30, 90, 120, 120, 300, 300, 600).map { it.seconds }, timeline.edges)
    }

    @Test
    fun aLiveStreamSaysHowFarBehindItIs() =
        test(Films.river, SimulatedMedia(duration = null)) {
            wait(2.seconds)
            player.seekToLive()
            wait(2.seconds)
            assertTrue(timeline.isLive)
            assertTrue(timeline.canScrub)
            player.seekBy((-90).seconds)
            wait(1.seconds)
            val behind = checkNotNull(timeline.behindLive)
            assertTrue(behind in 85.seconds..105.seconds, "$behind")
            assertEquals("\u2212${formatPlaybackTime(context, behind)}", timeline.timeText(context))
            assertFalse(timeline.isAtLiveEdge)
        }

    @Test
    fun closeToTheEdgeIsLive() {
        fun at(behind: Duration) =
            timeline(Progress(position = 1.minutes - behind, range = Duration.ZERO..1.minutes, liveEdge = 1.minutes))
        assertEquals(Duration.ZERO, at(4900.milliseconds).behindLive)
        assertTrue(at(4900.milliseconds).isAtLiveEdge)
        assertEquals(1f, at(4900.milliseconds).fraction) // there is nothing ahead that one could go to
        assertEquals(5.seconds, at(5.seconds).behindLive)
    }

    @Test
    fun aStreamWithoutAWayBackHasNoPlacesToGoTo() {
        fun of(length: Duration) =
            timeline(Progress(position = length, range = Duration.ZERO..length, liveEdge = length))
        assertFalse(of(30.seconds).canScrub)
        assertEquals(0, of(30.seconds).spokenSteps)
        assertTrue(of(1.minutes).canScrub)
    }

    @Test
    fun anAdSaysHowLongItTakesAndHasNoPlacesToGoTo() {
        val ad = Ad("ad", index = 0, count = 1, duration = 30.seconds)
        fun at(position: Duration) =
            timeline(Progress(range = Duration.ZERO..1.minutes, adPosition = position), PlayerState(ad = ad))
        assertFalse(at(Duration.ZERO).canScrub)
        assertEquals(30.seconds, at(Duration.ZERO).adTimeLeft)
        assertEquals(20.seconds, at(10200.milliseconds).adTimeLeft)
        assertEquals(1.seconds, at(29900.milliseconds).adTimeLeft)
        assertEquals(Duration.ZERO, at(31.seconds).adTimeLeft)
        assertNull(timeline(Progress(), PlayerState(ad = Ad("ad", index = 0, count = 1))).adTimeLeft)
    }

    @Test
    fun aClipBeginsAtZeroForTheViewer() {
        val timeline = timeline(Progress(position = 65.seconds, range = 1.minutes..2.minutes))
        assertEquals(65.seconds, timeline.time)
        assertEquals("0:05", timeline.timeText(context))
        assertEquals(1.minutes, timeline.length)
        assertEquals(5f / 60, timeline.fraction, absoluteTolerance = 0.0001f)
    }

    @Test
    fun aScreenReaderGoesInStepsOfTenSeconds() = test {
        wait(25.seconds)
        assertEquals(60, timeline.spokenSteps)
        assertEquals(2, timeline.spokenStep)
        timeline.seekToStep(6)
        assertEquals(1.minutes, player.position())
        wait(Duration.ZERO)
        assertEquals(6, timeline.spokenStep)
    }

    // How often a bar is drawn

    /** Reads the timeline as a bar does when it is drawn, and again when something in it has changed. */
    private class Bar(timeline: TimelineState, scope: CoroutineScope) {
        var draws = 0
        val job = scope.launch {
            snapshotFlow { timeline.fraction + timeline.bufferedFraction / 10_000 }.collect { draws++ }
        }
    }

    private fun Follower.drawBar() = Bar(timeline, scope.backgroundScope).also { wait(1.seconds) }

    /** A moment of Compose, which has no frames here. */
    private fun Follower.pass(time: Duration) = repeat((time / 10.milliseconds).toInt()) {
        Snapshot.sendApplyNotifications()
        wait(10.milliseconds)
    }

    @Test
    fun aBarIsDrawnAsOftenAsItMovesByAPixel() {
        for ((length, draws) in listOf(10.minutes to 200, 2.hours to 60, 10.seconds to 3750)) {
            test(item = SimulatedMedia(duration = length)) {
                player.setRepeat(Repeat.One)
                val bar = drawBar()
                pass(5.seconds)
                bar.draws = 0
                pass(1.minutes)
                // The seconds and what is loaded come on top.
                assertTrue(bar.draws in draws * 7 / 10..draws + 180, "${bar.draws} for $length")
            }
        }
    }

    @Test
    fun aPausedBarStillShowsWhatIsLoaded() = test {
        player.pause()
        simulation.stall()
        player.seekTo(5.minutes)
        val _ = drawBar()
        pass(20.seconds)
        assertEquals(timeline.fraction, timeline.bufferedFraction, absoluteTolerance = 0.001f)
        simulation.recover()
        pass(2.seconds)
        assertTrue(timeline.bufferedFraction > timeline.fraction + 0.01f)
    }

    @Test
    fun withoutABarNothingMoves() = test {
        val bar = drawBar()
        pass(5.seconds)
        bar.job.cancel()
        pass(1.seconds)
        var changes = 0
        val counting = Snapshot.registerGlobalWriteObserver { changes++ }
        pass(1.minutes)
        counting.dispose()
        assertTrue(changes <= 61, "$changes") // the time in words
    }

    @Test
    fun withoutMediaThereIsNothing() {
        val timeline = timeline(Progress(), PlayerState())
        assertFalse(timeline.canScrub)
        assertEquals(0f, timeline.fraction)
        assertEquals(0f, timeline.bufferedFraction)
        assertEquals(Duration.ZERO, timeline.time)
        assertNull(timeline.chapter)
        assertNull(timeline.marker)
    }

    /** Of a moment that stands still. */
    private fun timeline(
        progress: Progress,
        state: PlayerState = PlayerState(PlaybackStatus.Paused(), isReady = true),
    ) = TimelineState(PreviewXvpPlayer(state, progress))
}
