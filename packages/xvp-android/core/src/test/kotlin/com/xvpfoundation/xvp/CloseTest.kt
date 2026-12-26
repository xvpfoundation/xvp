package com.xvpfoundation.xvp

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
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest

@OptIn(InternalXvpApi::class)
class CloseTest {

    @Test
    fun nothingIsLeftToSee() = runTest {
        val simulation = playing()
        simulation.engine.showCues(listOf(Cue("Hallo", 0.seconds, 9.seconds)))
        simulation.player.close()
        assertEquals(PlayerState(), simulation.state)
        assertEquals(emptyList(), simulation.player.cues.value)
        assertEquals(Duration.ZERO, simulation.player.position())
        assertEquals(Progress(), simulation.player.progress())
        assertEquals(PlaybackStatistics(), simulation.player.statistics())
    }

    @Test
    fun commandsAfterwardsDoNothingAndTheLogSaysSoOnce() = runTest {
        val lines = ArrayList<String>()
        withLogger({ _, message, _ -> lines += message }) {
            val simulation = playing()
            simulation.player.close()
            simulation.settle()
            val said = simulation.wire.said.size
            for (command in commands) simulation.player.command()
            simulation.pass(1.minutes)
            assertEquals(PlayerState(), simulation.state)
            assertEquals(said, simulation.wire.said.size)
            assertNull(simulation.player.thumbnail(5.seconds))
            assertNull(simulation.player.snapshot())
            assertFalse(simulation.player.awaitReady())
        }
        assertEquals(listOf("open() does nothing, because the player is closed. Nor does any call after it"), lines)
    }

    @Test
    fun closingTwiceIsClosingOnce() = runTest {
        val simulation = playing()
        simulation.player.close()
        simulation.player.close()
        simulation.settle()
        assertEquals(1, simulation.wire.said.count { it == Wire.Close })
        assertEquals(1, simulation.events.count { it is PlayerEvent.Finished })
        simulation.player.awaitClosed()
    }

    @Test
    fun aPlayerThatNobodyHasUsedClosesToo() = runTest {
        val simulation = Simulation(this)
        simulation.player.close()
        simulation.player.awaitClosed()
        assertEquals(emptyList(), simulation.events)
    }

    @Test
    fun lateNewsAreIgnored() = runTest {
        val simulation = playing()
        simulation.player.close()
        val core = simulation.player.core
        core.onNews(News.Status(1, 9, News.Status.Phase.Ended, 0))
        core.onNews(News.Preview(1, 1, null))
        core.onFailed(1, 1, XvpException.Network())
        core.onRecovered(1, XvpException.Network())
        core.onHeld(PauseReason.OtherApp)
        core.onStopped(1, PauseReason.OtherApp)
        core.onAudioDeviceLost()
        simulation.settle()
        assertEquals(PlayerState(), simulation.state)
        assertEquals(2, simulation.events.size)
    }

    /** From inside of a collector or of `onEvent`, as an app might do it. */
    @Test
    fun itCanBeClosedFromInside() = runTest {
        val first = Simulation(this, onEvent = { player.close() })
        first.player.play(Media("a"))
        first.pass(1.minutes)
        assertEquals(PlayerState(), first.state)
        assertEquals(2, first.events.size)

        val second = Simulation(this)
        val _ = backgroundScope.launch { second.player.state.collect { if (it.isPlaying) second.player.close() } }
        second.player.play(Media("a"))
        second.pass(1.minutes)
        assertEquals(PlayerState(), second.state)
    }

    @Test
    fun whoeverWaitsGoesOn() = runTest {
        val simulation = Simulation(this) { SimulatedItem(loadsIn = 1.hours) }
        simulation.player.open(Media("a"))
        val ready = async { simulation.player.awaitReady() }
        val progress = async { simulation.player.thumbnail(1.seconds) }
        simulation.settle()
        simulation.player.close()
        assertFalse(ready.await())
        assertNull(progress.await())
        simulation.player.awaitClosed()
    }

    @Test
    fun whoeverListensHearsThatItIsOver() = runTest {
        val simulation = playing()
        val progress = async { simulation.player.progress(1.seconds).toList() }
        val statistics = async { simulation.player.statistics(Duration.INFINITE).toList() }
        val idle = async { simulation.player.statistics(1.seconds).toList() }
        simulation.pass(5.seconds)
        simulation.player.close()
        simulation.settle()
        assertTrue(progress.isCompleted && statistics.isCompleted && idle.isCompleted)
        // The last thing that they hear is about the film, and not about nothing.
        assertEquals(Media("a"), progress.await().last().media)
        assertTrue(idle.await().last().played >= 3.seconds, "${idle.await().last()}")
        assertEquals(emptyList(), simulation.player.progress(1.seconds).toList())
    }

    /** Nothing runs any more, so a test of two hours is over at once. */
    @Test
    fun nothingRunsAfterwards() = runTest {
        val simulation = playing()
        simulation.player.close()
        simulation.pass(24.hours)
        assertTrue(simulation.wire.said.last() == Wire.Close)
    }

    private val commands =
        listOf<XvpPlayer.() -> Unit>(
            { open(Media("b")) },
            { play(Media("b")) },
            { stop() },
            { play() },
            { pause() },
            { togglePlay() },
            { seekTo(1.minutes) },
            { seekBy(1.minutes) },
            { seekToLive() },
            { stepForward() },
            { stepBack() },
            { next() },
            { previous() },
            { skipTo(1) },
            { updateQueue { it.items + Media("c") } },
            { setRepeat(Repeat.All) },
            { setShuffled(true) },
            { setSpeed(2f) },
            { setVolume(0.5f) },
            { setMuted(true) },
            { setRepeatedRange(1.seconds..2.seconds) },
            { setAudioDelay(100.milliseconds) },
            { updateAudioEffects { it.copy(pitch = 2f) } },
            { setSubtitleDelay(100.milliseconds) },
            { setAudioDevice(null) },
            { updatePreferences { it.copy(maxHeight = 720) } },
            { selectVideo(null) },
            { selectAudio(Track.Audio("en")) },
            { selectSubtitles(null) },
            { selectSecondSubtitles(null) },
            { addSubtitles(SubtitleFile("mine.srt")) },
            { skipAd() },
        )

    private fun TestScope.playing(): Simulation {
        val simulation = Simulation(this)
        simulation.player.play(listOf(Media("a"), Media("b")))
        simulation.pass(100.milliseconds + 1.seconds)
        return simulation
    }
}
