package com.xvpfoundation.xvp

import kotlin.concurrent.thread
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.runTest

/** What the adapter of Media3 builds on. */
@OptIn(InternalXvpApi::class)
class PlayerMomentTest {

    private fun media(id: String) = Media("https://example.com/$id.mp4", id)

    @Test
    fun aMomentIsNeverHalfOfOneItemAndHalfOfAnother() {
        val life = CoroutineScope(Job())
        val engine =
            SimulatedEngine(life, Dispatchers.Default, TimeSource.Monotonic) {
                SimulatedItem(duration = 30.milliseconds, loadsIn = Duration.ZERO)
            }
        val player = XvpPlayer(PlayerCore(Wire(engine), interpreter = engine.interpreter))
        player.setRepeat(Repeat.All)
        player.play(List(5) { media("$it") })
        val end = TimeSource.Monotonic.markNow() + 2.seconds
        val commands = thread { while (end.hasNotPassedNow()) player.next() }
        var last = player.moment()
        var moments = 0
        while (end.hasNotPassedNow()) {
            val moment = player.moment()
            assertEquals(moment.state.queue.current, moment.progress.media)
            assertTrue(moment.number >= last.number)
            if (moment.state.queue.index != last.state.queue.index) assertNotEquals(last.jump, moment.jump)
            last = moment
            moments++
        }
        commands.join()
        player.close()
        life.cancel()
        assertTrue(moments > 100)
    }

    @Test
    fun aChangeThatWasTakenBackIsStillNews() = runTest {
        val simulation = Simulation(this)
        val player = simulation.player
        simulation.settle()
        val seen = ArrayList<Long>()
        val states = ArrayList<PlayerState>()
        val _ = backgroundScope.launch(StandardTestDispatcher(testScheduler)) { player.change.collect(seen::add) }
        val _ = backgroundScope.launch(StandardTestDispatcher(testScheduler)) { player.state.collect(states::add) }
        simulation.settle()
        player.setSpeed(2f)
        player.setSpeed(1f)
        simulation.settle()
        assertEquals(1, states.size)
        assertEquals(2, seen.size)
        assertEquals(player.moment().number, seen.last())

        // The state says nothing of a wish for an empty player.
        player.wish(true)
        simulation.settle()
        assertEquals(1, states.size)
        assertEquals(3, seen.size)
    }

    @Test
    fun aJumpSaysWhetherSomebodyHasAskedForIt() = runTest {
        val simulation = Simulation(this) { SimulatedItem(duration = 5.seconds) }
        val player = simulation.player
        player.play(listOf(media("a"), media("b"), media("c")))
        simulation.pass(1.seconds)
        val first = player.moment()
        player.seekTo(4.seconds)
        val sought = player.moment()
        assertNotEquals(first.jump, sought.jump)
        assertFalse(sought.hasFollowed)

        simulation.pass(2.seconds)
        val followed = player.moment()
        assertEquals("b", followed.state.media?.id)
        assertNotEquals(sought.jump, followed.jump)
        assertTrue(followed.hasFollowed)

        player.next()
        assertFalse(player.moment().hasFollowed)

        player.setRepeat(Repeat.One)
        val before = player.moment()
        simulation.pass(6.seconds)
        assertEquals("c", player.state.value.media?.id)
        assertNotEquals(before.jump, player.moment().jump)
        assertTrue(player.moment().hasFollowed)
    }

    @Test
    fun aPressCountsAlsoIfNothingIsDifferentThen() = runTest {
        val simulation = Simulation(this) { SimulatedItem(duration = 5.seconds) }
        val player = simulation.player
        player.open(listOf(media("a"), media("b")))
        val first = player.moment().presses
        player.pause()
        assertEquals(first + 1, player.moment().presses)
        player.play()
        player.play()
        assertEquals(first + 3, player.moment().presses)
        simulation.pass(6.seconds)
        assertEquals("b", player.state.value.media?.id)
        assertEquals(first + 3, player.moment().presses)
    }

    @Test
    fun aWishLeavesWhatIsOverAsItIs() = runTest {
        val simulation = Simulation(this) { SimulatedItem(duration = 5.seconds) }
        val player = simulation.player
        player.play(media("a"))
        simulation.pass(6.seconds)
        player.wish(false)
        player.wish(true)
        simulation.pass(1.seconds)
        assertEquals(PlaybackStatus.Ended, player.state.value.status)
        assertTrue(player.moment().wantsToPlay)
        // With the wish, a seek is enough.
        player.seekTo(1.seconds)
        simulation.pass(1.seconds)
        assertTrue(player.state.value.isPlaying)

        player.empty()
        assertTrue(player.moment().wantsToPlay)
        player.open(media("b"))
        simulation.pass(1.seconds)
        assertTrue(player.state.value.isPlaying)
        player.stop()
        assertFalse(player.moment().wantsToPlay)
    }

    @Test
    fun whoeverPausesAtTheBorderOfTwoItemsGoesOnWithTheNextOne() = runTest {
        val simulation = Simulation(this) { SimulatedItem(duration = 5.seconds) }
        val player = simulation.player
        player.open(listOf(media("a"), media("b")))
        simulation.pass(1.seconds)
        player.seekTo(5.seconds)
        simulation.pass(1.seconds)
        assertEquals("a", player.state.value.media?.id)
        player.wish(true)
        simulation.pass(1.seconds)
        assertEquals("b", player.state.value.media?.id)
        assertTrue(player.state.value.isPlaying)
    }
}
