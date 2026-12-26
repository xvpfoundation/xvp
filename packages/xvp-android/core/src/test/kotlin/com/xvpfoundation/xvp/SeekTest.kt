package com.xvpfoundation.xvp

import com.xvpfoundation.xvp.PlaybackStatus.Buffering
import com.xvpfoundation.xvp.PlaybackStatus.Ended
import com.xvpfoundation.xvp.PlaybackStatus.Loading
import com.xvpfoundation.xvp.PlaybackStatus.Paused
import com.xvpfoundation.xvp.PlaybackStatus.Playing
import com.xvpfoundation.xvp.PlaybackStatus.Reconnecting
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
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest

@OptIn(InternalXvpApi::class)
class SeekTest {

    @Test
    fun aSeekGoesToItsPlace() = runTest {
        val simulation = playing()
        simulation.player.seekTo(5.minutes)
        // Before anybody else has done anything.
        assertEquals(5.minutes, simulation.player.position())
        assertTrue(simulation.state.isSeeking)
        simulation.pass(100.milliseconds)
        assertFalse(simulation.state.isSeeking)
        assertEquals(5.minutes, simulation.player.position())
        simulation.pass(1.seconds)
        assertEquals(5.minutes + 1.seconds, simulation.player.position())
    }

    /** "A seek alone changes neither", section 6.1. */
    @Test
    fun aSeekDoesNotFlicker() = runTest {
        val simulation = playing()
        simulation.forgetStates()
        for (minute in 9 downTo 1) {
            simulation.player.seekTo(minute.minutes)
            simulation.pass(150.milliseconds)
        }
        assertTrue(simulation.states.all { it.isPlaying && it.canPause && !it.isWaiting && it.isReady })
        // Three things to say for each: where it goes, that it is there, and nothing else.
        assertTrue(simulation.states.size <= 1 + 2 * 9, "${simulation.states.size}")
    }

    /** But who waits for long has to know why. */
    @Test
    fun aSlowSeekShowsASpinner() = runTest {
        val simulation = playing(SimulatedItem(loadsIn = 1.seconds))
        simulation.player.seekTo(5.minutes)
        simulation.pass(299.milliseconds)
        assertEquals(Playing, simulation.state.status)
        simulation.pass(1.milliseconds)
        assertEquals(Buffering, simulation.state.status)
        assertTrue(simulation.state.isSeeking)
        simulation.pass(700.milliseconds)
        assertEquals(Playing, simulation.state.status)
        assertEquals(5.minutes, simulation.player.position())
    }

    /** Whoever drags the slider in a tunnel sees one spinner, and not a new one with each step. */
    @Test
    fun aSeekDoesNotMakeASpinnerBlink() = runTest {
        val cuts = listOf(SimulatedEngine::stall to Buffering, SimulatedEngine::disconnect to Reconnecting(1))
        for ((cut, status) in cuts) {
            val simulation = playing()
            cut(simulation.engine)
            simulation.pass(1.minutes)
            assertEquals(status, simulation.state.status)
            simulation.forgetStates()
            for (second in 100..200 step 10) {
                simulation.player.seekTo(second.seconds)
                simulation.pass(20.milliseconds)
            }
            simulation.pass(1.seconds)
            assertEquals(listOf(status), simulation.statuses())
            simulation.engine.recover()
            simulation.pass(1.seconds)
            // Whoever has a connection again may still wait for media.
            assertEquals(listOf(status, Buffering, Playing).distinct(), simulation.statuses())
        }
    }

    @Test
    fun aSeekWhilePausedStaysPaused() = runTest {
        val simulation = playing()
        simulation.player.pause()
        simulation.player.seekTo(5.minutes)
        assertEquals(Paused(), simulation.state.status)
        assertTrue(simulation.state.isSeeking)
        simulation.pass(1.minutes)
        assertFalse(simulation.state.isSeeking)
        assertEquals(5.minutes, simulation.player.position())
        assertEquals(Paused(), simulation.state.status)
    }

    @Test
    fun quickStepsAddUp() = runTest {
        val simulation = playing()
        repeat(6) { simulation.player.seekBy(20.seconds) }
        assertEquals(121.seconds, simulation.player.position())
        repeat(2) { simulation.player.seekBy(-15.seconds) }
        simulation.pass(100.milliseconds)
        assertEquals(91.seconds, simulation.player.position())
    }

    @Test
    fun theLastOfManySeeksCounts() = runTest {
        val simulation = playing()
        for (second in 0..500 step 20) simulation.player.seekTo(second.seconds)
        assertEquals(500.seconds, simulation.player.position())
        simulation.pass(100.milliseconds)
        assertEquals(500.seconds, simulation.player.position())
        assertFalse(simulation.state.isSeeking)
        assertEquals(Playing, simulation.state.status)
    }

    @Test
    fun aPlaceOutOfRangeIsTheNearestOne() = runTest {
        val simulation = playing()
        simulation.player.seekTo(-5.minutes)
        assertEquals(Duration.ZERO, simulation.player.position())
        simulation.player.pause()
        simulation.player.seekTo(5.hours)
        assertEquals(10.minutes, simulation.player.position())
        simulation.player.seekTo(-Duration.INFINITE)
        assertEquals(Duration.ZERO, simulation.player.position())
        simulation.player.seekTo(Duration.INFINITE)
        assertEquals(10.minutes, simulation.player.position())
    }

    @Test
    fun aSeekToTheEndEndsIt() = runTest {
        val simulation = playing()
        simulation.player.seekTo(10.minutes)
        simulation.pass(1.seconds)
        assertEquals(Ended, simulation.state.status)
        assertFalse(simulation.state.isSeeking)
        assertEquals(10.minutes, simulation.player.position())
    }

    /** The item opens there, and is not loaded from its beginning first. */
    @Test
    fun aSeekWhileItLoadsCounts() = runTest {
        val simulation = Simulation(this)
        simulation.player.play(Media("film"))
        simulation.player.seekTo(5.minutes)
        assertEquals(Loading, simulation.state.status)
        assertEquals(5.minutes, simulation.player.position())
        simulation.pass(200.milliseconds)
        assertEquals(Playing, simulation.state.status)
        simulation.pass(1.seconds)
        assertTrue(simulation.player.position() in 5.minutes + 1.seconds..5.minutes + 1.1.seconds)
    }

    @Test
    fun aSeekAfterAFailureTriesAgainThere() = runTest {
        val simulation = playing()
        simulation.engine.fail(XvpException.Damaged("no end"))
        simulation.player.seekTo(5.minutes)
        assertEquals(Loading, simulation.state.status)
        assertEquals(5.minutes, simulation.player.position())
        simulation.pass(100.milliseconds)
        assertEquals(Playing, simulation.state.status)
        assertEquals(5.minutes, simulation.player.position())
    }

    // Picture by picture

    @Test
    fun aStepPausesAndMovesOnePicture() = runTest {
        val simulation = playing()
        simulation.player.stepForward()
        assertEquals(Paused(), simulation.state.status)
        assertTrue(simulation.state.isSeeking)
        assertEquals(1.seconds, simulation.player.position())
        simulation.pass(1.seconds)
        assertFalse(simulation.state.isSeeking)
        assertEquals(1.seconds + 40.milliseconds, simulation.player.position())
        repeat(3) { simulation.player.stepBack() }
        simulation.pass(1.seconds)
        assertEquals(1.seconds - 80.milliseconds, simulation.player.position())
        assertEquals(Paused(), simulation.state.status)
    }

    @Test
    fun behindTheLastPictureThereIsNoOther() = runTest {
        val simulation = playing()
        simulation.pass(10.minutes)
        simulation.player.stepForward()
        simulation.settle()
        assertEquals(Ended, simulation.state.status)
        assertFalse(simulation.state.isSeeking)
        simulation.player.stepBack()
        simulation.pass(1.seconds)
        assertEquals(Paused(), simulation.state.status)
        assertEquals(10.minutes - 40.milliseconds, simulation.player.position())
    }

    // Live

    @Test
    fun aLiveStreamHasAnEdge() = runTest {
        val simulation = playing(SimulatedItem(duration = null))
        assertTrue(simulation.state.isLive)
        assertNull(simulation.state.duration)
        val edge = checkNotNull(simulation.player.progress().liveEdge)
        assertTrue(edge - simulation.player.position() < 3.seconds)
        simulation.player.seekBy(-5.minutes)
        simulation.pass(1.minutes)
        assertTrue(checkNotNull(simulation.player.progress().liveEdge) - simulation.player.position() > 4.minutes)
        simulation.player.seekToLive()
        simulation.pass(5.seconds)
        assertTrue(checkNotNull(simulation.player.progress().liveEdge) - simulation.player.position() < 3.seconds)
        assertEquals(Playing, simulation.state.status)
    }

    @Test
    fun aFilmHasNoLiveEdge() = runTest {
        val simulation = playing()
        simulation.player.seekToLive()
        simulation.pass(1.seconds)
        assertEquals(2.seconds, simulation.player.position())
    }

    // Waiting for it

    @Test
    fun awaitReadyWaitsForTheLastCommand() = runTest {
        val simulation = Simulation(this)
        simulation.player.open(Media("film"))
        assertTrue(simulation.player.awaitReady())
        assertTrue(simulation.state.isReady)
        simulation.player.seekTo(5.minutes)
        assertTrue(simulation.player.awaitReady())
        assertFalse(simulation.state.isSeeking)
        simulation.player.stepForward()
        assertTrue(simulation.player.awaitReady())
        assertEquals(5.minutes + 40.milliseconds, simulation.player.position())
        // Nothing to wait for.
        assertTrue(simulation.player.awaitReady())
    }

    @Test
    fun awaitReadySaysNoIfThereIsNothing() = runTest {
        val simulation = Simulation(this) { SimulatedItem(error = XvpException.Damaged("no end")) }
        assertFalse(simulation.player.awaitReady())
        simulation.player.open(Media("bad"))
        assertFalse(simulation.player.awaitReady())
        simulation.player.close()
        assertFalse(simulation.player.awaitReady())
    }

    @Test
    fun whoeverWaitsHearsOfAStopAndOfTheEnd() = runTest {
        val simulation = Simulation(this) { SimulatedItem(loadsIn = 1.hours) }
        simulation.player.open(Media("film"))
        val first = async { simulation.player.awaitReady() }
        simulation.pass(1.seconds)
        simulation.player.stop()
        assertFalse(first.await())
        simulation.player.open(Media("film"))
        val second = async { simulation.player.awaitReady() }
        simulation.pass(1.seconds)
        simulation.player.close()
        assertFalse(second.await())
    }

    @Test
    fun whoeverStopsWaitingChangesNothing() = runTest {
        val simulation = Simulation(this)
        simulation.player.play(Media("film"))
        val waiting = async { simulation.player.awaitReady() }
        simulation.pass(10.milliseconds)
        waiting.cancelAndJoin()
        simulation.pass(1.seconds)
        assertEquals(Playing, simulation.state.status)
    }

    /** The next item takes the place of the one that somebody waits for. */
    @Test
    fun awaitReadyGoesAlongToTheNextItem() = runTest {
        val simulation = Simulation(this) { SimulatedItem(loadsIn = if (it.id == "a") 1.hours else 100.milliseconds) }
        simulation.player.open(listOf(Media("a"), Media("b")))
        val waiting = async { simulation.player.awaitReady() }
        simulation.pass(1.seconds)
        simulation.player.next()
        assertTrue(waiting.await())
        assertEquals("b", simulation.state.media?.id)
    }

    private fun TestScope.playing(item: SimulatedItem = SimulatedItem()): Simulation {
        val simulation = Simulation(this) { item }
        simulation.player.play(Media("film"))
        simulation.pass(item.loadsIn + 1.seconds)
        assertEquals(Playing, simulation.state.status)
        return simulation
    }
}
