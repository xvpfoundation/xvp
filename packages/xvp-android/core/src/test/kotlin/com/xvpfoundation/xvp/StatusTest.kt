package com.xvpfoundation.xvp

import com.xvpfoundation.xvp.PlaybackStatus.Buffering
import com.xvpfoundation.xvp.PlaybackStatus.Ended
import com.xvpfoundation.xvp.PlaybackStatus.Failed
import com.xvpfoundation.xvp.PlaybackStatus.Idle
import com.xvpfoundation.xvp.PlaybackStatus.Interrupted
import com.xvpfoundation.xvp.PlaybackStatus.Loading
import com.xvpfoundation.xvp.PlaybackStatus.Paused
import com.xvpfoundation.xvp.PlaybackStatus.Playing
import com.xvpfoundation.xvp.PlaybackStatus.Reconnecting
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest

/** Each row of the tables in sections 6.1 and 6.3 of the plan for the API. */
@OptIn(InternalXvpApi::class)
class StatusTest {

    private val film = Media("film")

    @Test
    fun aNewPlayerIsEmpty() = runTest {
        val simulation = Simulation(this)
        simulation.settle()
        assertEquals(PlayerState(), simulation.state)
        assertEquals(Duration.ZERO, simulation.player.position())
        assertEquals(Progress(), simulation.player.progress())
    }

    @Test
    fun openShowsTheFirstPictureAndWaits() = runTest {
        val simulation = Simulation(this)
        simulation.player.open(film)
        // At once, although nobody has run yet.
        assertEquals(Paused(), simulation.state.status)
        assertSame(film, simulation.state.media)
        assertFalse(simulation.state.isReady)
        simulation.pass(200.milliseconds)
        assertTrue(simulation.state.isReady)
        assertEquals(Paused(), simulation.state.status)
        assertEquals(10.minutes, simulation.state.duration)
        simulation.pass(1.hours)
        assertEquals(Duration.ZERO, simulation.player.position())
        assertEquals(listOf(Idle, Paused()), simulation.statuses())
    }

    @Test
    fun playLoadsAndPlays() = runTest {
        val simulation = Simulation(this)
        simulation.player.play(film)
        assertEquals(Loading, simulation.state.status)
        simulation.pass(100.milliseconds)
        assertEquals(Playing, simulation.state.status)
        assertTrue(simulation.state.isReady)
        simulation.pass(5.seconds)
        assertEquals(5.seconds, simulation.player.position())
        assertEquals(listOf(Idle, Loading, Playing), simulation.statuses())
    }

    // Why it does not play

    @Test
    fun aPauseLastsUntilSomebodyPlays() = runTest {
        val simulation = playing()
        simulation.player.pause()
        assertEquals(Paused(PauseReason.Requested), simulation.state.status)
        simulation.pass(1.hours)
        assertEquals(1.seconds, simulation.player.position())
        simulation.player.play()
        assertEquals(Playing, simulation.state.status)
        simulation.pass(1.seconds)
        assertEquals(2.seconds, simulation.player.position())
    }

    @Test
    fun aCallHoldsItAndThenItGoesOn() = runTest {
        val simulation = playing()
        simulation.engine.interrupt(PauseReason.OtherApp)
        assertEquals(Interrupted(PauseReason.OtherApp), simulation.state.status)
        simulation.pass(5.minutes)
        assertEquals(1.seconds, simulation.player.position())
        simulation.engine.endInterruption()
        assertEquals(Playing, simulation.state.status)
        simulation.pass(1.seconds)
        assertEquals(2.seconds, simulation.player.position())
    }

    @Test
    fun whoPausesDuringACallStaysPausedAfterIt() = runTest {
        val simulation = playing()
        simulation.engine.interrupt(PauseReason.OtherApp)
        simulation.player.pause()
        assertEquals(Paused(), simulation.state.status)
        simulation.engine.endInterruption()
        simulation.pass(1.seconds)
        assertEquals(Paused(), simulation.state.status)
    }

    @Test
    fun whoPlaysDuringACallHasToWait() = runTest {
        val simulation = playing()
        simulation.player.pause()
        simulation.settle()
        simulation.engine.interrupt(PauseReason.OtherApp)
        assertEquals(Paused(), simulation.state.status)
        simulation.player.play()
        assertEquals(Interrupted(PauseReason.OtherApp), simulation.state.status)
        simulation.engine.endInterruption()
        assertEquals(Playing, simulation.state.status)
    }

    @Test
    fun anotherAppThatPlaysForGoodPausesIt() = runTest { stopsFor(PauseReason.OtherApp) }

    @Test
    fun headphonesThatGoPauseIt() = runTest { stopsFor(PauseReason.Disconnected) }

    @Test
    fun androidCanRefuseTheSound() = runTest { stopsFor(PauseReason.NotAllowed) }

    private fun TestScope.stopsFor(reason: PauseReason) {
        val simulation = playing()
        simulation.engine.loseFocus(reason)
        assertEquals(Paused(reason), simulation.state.status)
        simulation.pass(1.hours)
        assertEquals(Paused(reason), simulation.state.status)
        assertEquals(1.seconds, simulation.player.position())
        simulation.player.play()
        simulation.pass(1.seconds)
        assertEquals(Playing, simulation.state.status)
        assertEquals(2.seconds, simulation.player.position())
    }

    @Test
    fun inTheBackgroundItWaitsForTheViewer() = runTest {
        val simulation = playing()
        simulation.engine.interrupt(PauseReason.Background)
        assertEquals(Interrupted(PauseReason.Background), simulation.state.status)
        simulation.engine.endInterruption()
        assertEquals(Playing, simulation.state.status)
    }

    /** The two cross on their way. What the viewer says last counts. */
    @Test
    fun playAfterALossStillCounts() = runTest {
        val simulation = playing()
        val (before) = simulation.wire.said.filterIsInstance<Wire.Play>().last()
        simulation.player.play()
        simulation.player.core.onStopped(before, PauseReason.OtherApp)
        simulation.pass(1.seconds)
        assertEquals(Playing, simulation.state.status)
        assertEquals(2.seconds, simulation.player.position())
        val (last) = simulation.wire.said.filterIsInstance<Wire.Play>().last()
        simulation.player.core.onStopped(last, PauseReason.OtherApp)
        assertEquals(Paused(PauseReason.OtherApp), simulation.state.status)
    }

    // The network

    @Test
    fun aLostConnectionPlaysWhatIsLeft() = runTest {
        val simulation = playing()
        simulation.engine.disconnect()
        simulation.pass(9.seconds)
        assertEquals(Playing, simulation.state.status)
        simulation.pass(2.seconds)
        assertEquals(Reconnecting(1), simulation.state.status)
        assertEquals(11.seconds, simulation.player.position())
        simulation.pass(8.hours)
        assertEquals(Reconnecting(1), simulation.state.status)
        simulation.engine.recover()
        assertEquals(Playing, simulation.state.status)
        simulation.pass(1.seconds)
        assertEquals(12.seconds, simulation.player.position())
    }

    @Test
    fun aSlowServerStallsIt() = runTest {
        val simulation = playing()
        simulation.engine.stall()
        simulation.pass(11.seconds)
        assertEquals(Buffering, simulation.state.status)
        simulation.engine.recover()
        assertEquals(Playing, simulation.state.status)
        assertEquals(1, simulation.player.statistics().stallCount)
        assertEquals(1.seconds, simulation.player.statistics().stallTime)
    }

    @Test
    fun aServerThatNeverAnswersIsAFailure() = runTest {
        val simulation = playing()
        val error = XvpException.Network()
        simulation.engine.fail(error)
        assertEquals(Failed(error), simulation.state.status)
        assertSame(error, simulation.state.error)
        assertEquals(1.seconds, simulation.player.position())
        simulation.pass(1.hours)
        assertEquals(Failed(error), simulation.state.status)
        // It tries again at the same place, because nobody has said that they want no more.
        simulation.player.play()
        assertEquals(Loading, simulation.state.status)
        assertEquals(1.seconds, simulation.player.position())
        simulation.pass(1.seconds + 100.milliseconds)
        assertEquals(Playing, simulation.state.status)
        assertEquals(2.seconds, simulation.player.position())
    }

    @Test
    fun withoutANetworkNothingOpens() = runTest {
        val simulation = Simulation(this)
        simulation.engine.disconnect()
        simulation.player.play(film)
        simulation.pass(1.seconds)
        assertIs<XvpException.Network>(simulation.state.error)
        assertEquals(listOf(Idle, Loading, simulation.state.status), simulation.statuses())
        simulation.engine.recover()
        simulation.player.play()
        simulation.pass(100.milliseconds)
        assertEquals(Playing, simulation.state.status)
    }

    // The end

    @Test
    fun afterTheEndPlayStartsOver() = runTest {
        val simulation = playing()
        simulation.pass(10.minutes)
        assertEquals(Ended, simulation.state.status)
        assertEquals(10.minutes, simulation.player.position())
        assertFalse(simulation.state.canPause)
        simulation.pass(1.hours)
        assertEquals(Ended, simulation.state.status)
        simulation.player.play()
        assertEquals(Duration.ZERO, simulation.player.position())
        assertEquals(Playing, simulation.state.status)
        simulation.pass(100.milliseconds + 1.seconds)
        assertEquals(1.seconds, simulation.player.position())
    }

    @Test
    fun aPauseAfterTheEndDoesNotHideIt() = runTest {
        val simulation = playing()
        simulation.pass(10.minutes)
        simulation.forgetStates()
        simulation.player.pause()
        simulation.pass(1.seconds)
        assertEquals(listOf<PlaybackStatus>(Ended), simulation.statuses())
        // But it counts: whoever goes back finds a pause.
        simulation.player.seekTo(1.minutes)
        assertEquals(Paused(), simulation.state.status)
        simulation.pass(1.seconds)
        assertEquals(1.minutes, simulation.player.position())
    }

    @Test
    fun aSeekAfterTheEndPlaysOn() = runTest {
        val simulation = playing()
        simulation.pass(10.minutes)
        simulation.player.seekTo(9.minutes)
        assertEquals(Playing, simulation.state.status)
        // The picture on the screen is still that of the end.
        assertTrue(simulation.state.isSeeking)
        simulation.pass(100.milliseconds + 1.seconds)
        assertEquals(9.minutes + 1.seconds, simulation.player.position())
    }

    @Test
    fun stopEmptiesThePlayerAndTheWish() = runTest {
        val simulation = playing()
        simulation.player.setVolume(0.5f)
        simulation.player.stop()
        assertEquals(PlayerState(volume = 0.5f), simulation.state)
        assertEquals(Duration.ZERO, simulation.player.position())
        simulation.settle()
        simulation.player.open(film)
        simulation.pass(1.seconds)
        assertEquals(Paused(), simulation.state.status)
    }

    // One button

    @Test
    fun oneButtonDoesBoth() = runTest {
        val simulation = Simulation(this)
        val player = simulation.player
        player.open(film)
        player.togglePlay()
        assertEquals(Loading, simulation.state.status)
        player.togglePlay()
        assertEquals(Paused(), simulation.state.status)
        player.togglePlay()
        simulation.pass(1.seconds)
        assertEquals(Playing, simulation.state.status)
        simulation.engine.interrupt(PauseReason.OtherApp)
        player.togglePlay() // the button shows "play" now, and whoever presses it wants that
        assertEquals(Interrupted(PauseReason.OtherApp), simulation.state.status)
        simulation.engine.endInterruption()
        assertEquals(Playing, simulation.state.status)
        simulation.pass(10.minutes)
        assertEquals(Ended, simulation.state.status)
        player.togglePlay()
        assertEquals(Playing, simulation.state.status)
    }

    private fun TestScope.playing(): Simulation {
        val simulation = Simulation(this)
        simulation.player.play(film)
        simulation.pass(100.milliseconds + 1.seconds)
        assertEquals(1.seconds, simulation.player.position())
        return simulation
    }
}
