package com.xvpfoundation.xvp.ui

import com.xvpfoundation.xvp.Ad
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class ControlsStateTest {

    /** With a film that plays. */
    private fun test(item: SimulatedMedia = SimulatedMedia(), test: suspend Follower.() -> Unit) = runTest {
        val simulation = PlayerSimulation(this) { item }
        val controls = ControlsState(simulation.player)
        backgroundScope.launch { controls.follow() }
        controls.toggle()
        assertTrue(controls.isVisible) // because there is nothing else to see
        simulation.player.play(Media("film"))
        controls.toggle()
        assertTrue(controls.isVisible)
        simulation.player.awaitReady()
        wait(Duration.ZERO)
        Follower(this, simulation, controls).test()
    }

    private class Follower(val scope: TestScope, val simulation: PlayerSimulation, val controls: ControlsState) {
        val player = simulation.player

        fun wait(time: Duration) = scope.wait(time)
    }

    @Test
    fun theyGoAwayWhileTheVideoPlays() = test {
        wait(2.seconds)
        assertTrue(controls.isVisible)
        wait(2.seconds)
        assertFalse(controls.isVisible)
    }

    @Test
    fun aTouchBeginsTheTimeAgain() = test {
        wait(2.seconds)
        controls.stay()
        wait(2.seconds)
        assertTrue(controls.isVisible)
        wait(1.seconds)
        assertFalse(controls.isVisible)
        controls.stay()
        assertFalse(controls.isVisible)
    }

    @Test
    fun theyStayUntilNobodyHoldsThem() = test {
        controls.hide()
        val menu = scope.backgroundScope.launch { controls.hold() }
        val finger = scope.backgroundScope.launch { controls.hold() }
        wait(1.minutes)
        assertTrue(controls.isVisible)
        menu.cancel()
        wait(1.minutes)
        assertTrue(controls.isVisible)
        finger.cancel()
        wait(2.seconds)
        assertTrue(controls.isVisible)
        wait(2.seconds)
        assertFalse(controls.isVisible)
    }

    @Test
    fun theyStayWhileTheVideoIsPaused() = test {
        player.pause()
        wait(1.minutes)
        assertTrue(controls.isVisible)
        player.play()
        wait(4.seconds)
        assertFalse(controls.isVisible)
    }

    @Test
    fun theyStayForSoundAlone() =
        test(SimulatedMedia(videoSize = null)) {
            wait(1.minutes)
            assertTrue(controls.isVisible)
        }

    @Test
    fun theyComeWhenTheViewerHasToDoSomething() = test {
        wait(4.seconds)
        player.pause()
        wait(Duration.ZERO)
        assertTrue(controls.isVisible)

        player.play()
        wait(4.seconds)
        simulation.fail(XvpException.Network())
        wait(Duration.ZERO)
        assertTrue(controls.isVisible)

        player.play()
        wait(4.seconds)
        assertFalse(controls.isVisible)
        player.seekTo(10.minutes)
        wait(1.seconds)
        assertTrue(controls.isVisible)
    }

    @Test
    fun theyDoNotComeForWhatEndsByItself() = test {
        wait(4.seconds)
        simulation.stall()
        wait(11.seconds)
        assertTrue(player.state.value.isWaiting)
        assertFalse(controls.isVisible)
        simulation.recover()
        wait(1.seconds)
        assertFalse(controls.isVisible)
        player.pause()
        wait(Duration.ZERO)
        controls.hide()
        player.play()
        wait(1.seconds)
        assertFalse(controls.isVisible)
    }

    @Test
    fun theyComeWithEachAdAndWhenOneCanSkipIt() = test {
        fun ad(id: String, canSkip: Boolean = false) = Ad(id, index = 0, count = 2, canSkip = canSkip)
        wait(4.seconds)
        for (ad in listOf(ad("one"), ad("one", canSkip = true), ad("two"))) {
            simulation.showAd(ad)
            wait(Duration.ZERO)
            assertTrue(controls.isVisible, "$ad")
            wait(4.seconds)
            assertFalse(controls.isVisible, "$ad")
        }
        simulation.showAd(null)
        wait(Duration.ZERO)
        assertFalse(controls.isVisible)
    }

    @Test
    fun aTapSendsThemAwayUnlessTheViewerNeedsThem() = test {
        controls.toggle()
        assertFalse(controls.isVisible)
        controls.toggle()
        assertTrue(controls.isVisible)

        player.pause()
        wait(Duration.ZERO)
        controls.toggle()
        assertFalse(controls.isVisible)

        simulation.fail(XvpException.Network())
        wait(Duration.ZERO)
        controls.toggle()
        assertTrue(controls.isVisible)

        player.stop()
        wait(Duration.ZERO)
        controls.toggle()
        assertTrue(controls.isVisible)
    }

    @Test
    fun theyStayForWhoeverHearsTheScreen() = test {
        controls.recommended = { Duration.INFINITE }
        controls.show()
        wait(10.minutes)
        assertTrue(controls.isVisible)
        controls.toggle()
        assertTrue(controls.isVisible)
    }

    @Test
    fun whoAskedForMoreTimeGetsIt() = test {
        controls.recommended = { it * 4 }
        controls.show()
        wait(11.seconds)
        assertTrue(controls.isVisible)
        wait(2.seconds)
        assertFalse(controls.isVisible)
    }
}
