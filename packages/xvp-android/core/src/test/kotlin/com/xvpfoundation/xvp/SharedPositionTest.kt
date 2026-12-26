package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest

@OptIn(ExperimentalCoroutinesApi::class, InternalXvpApi::class)
class SharedPositionTest {

    // Telling it

    @Test
    fun itComesAtOnceAndAfterEachChange() = runTest {
        val simulation = playing()
        val told = simulation.listen()
        assertEquals(SharedPosition("a", 1.seconds, simulation.engine.clock.now(), 1f), told.single())
        fun changes(change: () -> Unit): List<Triple<String, Duration, Float>> {
            told.clear()
            change()
            simulation.pass(1.seconds)
            return told.map { Triple(it.mediaId, it.position, it.speed) }
        }
        val player = simulation.player
        assertEquals(listOf(Triple("a", 1.seconds, 0f)), changes { player.pause() })
        assertEquals(listOf(Triple("a", 1.hours, 0f)), changes { player.seekTo(1.hours) })
        assertEquals(listOf(Triple("a", 1.hours, 1f)), changes { player.play() })
        assertEquals(listOf(Triple("a", 1.hours + 1.seconds, 2f)), changes { player.setSpeed(2f) })
        // Until the picture is there, it stands still.
        assertEquals(listOf(0f, 2f), changes { player.seekTo(0.hours) }.map { it.third })
        assertEquals(listOf(Triple("b", 0.seconds, 0f), Triple("b", 0.seconds, 2f)), changes { player.next() })
        // Nobody else sees any of that.
        assertEquals(emptyList(), changes { player.setVolume(0.5f) })
        val before = player.position()
        assertEquals(listOf(Triple("b", before, 0f)), changes { player.stop() })
        assertEquals(emptyList(), changes { player.close() })
    }

    @Test
    fun aStallIsAChange() = runTest {
        val simulation = playing()
        val told = simulation.listen()
        simulation.engine.stall()
        simulation.pass(1.minutes)
        assertEquals(listOf(1f, 0f), told.map { it.speed })
        assertEquals(simulation.player.position(), told.last().position)
        simulation.engine.recover()
        simulation.pass(1.minutes)
        assertEquals(listOf(1f, 0f, 1f), told.map { it.speed })
    }

    @Test
    fun withoutAnItemThereIsNothingToTell() = runTest {
        val simulation = Simulation(this)
        val told = simulation.listen()
        simulation.pass(1.minutes)
        assertEquals(emptyList(), told)
    }

    /** The clock of the sound is never quite that of the device. After a film, two rooms would be a second apart. */
    @Test
    fun whoeverKnowsTheLastOneKnowsWhereItIs() = runTest {
        val simulation = playing(drift = 1.0001)
        val told = simulation.listen()
        repeat(110) {
            simulation.pass(1.minutes)
            val distance = told.last().at(simulation.engine.clock.now()) - simulation.player.position()
            assertTrue(distance.absoluteValue < 50.milliseconds, "$distance after $it minutes")
        }
        // Once in seven minutes is no burden for anybody.
        assertTrue(told.size < 20, "${told.size}")
    }

    @Test
    fun whatComesFromElsewhereCanBeAnything() {
        val time = Instant.fromEpochSeconds(0)
        assertEquals(0f, SharedPosition("a", 1.seconds, time, -1f).speed)
        val fast = SharedPosition("a", Duration.INFINITE, Instant.DISTANT_PAST, Float.POSITIVE_INFINITY)
        assertEquals(4f, fast.speed)
        assertEquals(Duration.INFINITE, fast.at(Instant.DISTANT_FUTURE))
    }

    // Following

    @Test
    fun whoeverComesLaterBeginsWhereTheOthersAre() = runTest {
        val leader = playing()
        leader.pass(5.minutes)
        val follower = simulation()
        follower.player.open(film)
        follower.follow(leader)
        follower.pass(1.seconds)
        assertEquals(PlaybackStatus.Playing, follower.state.status)
        // It has not loaded the beginning first.
        assertEquals(1, follower.wire.commands<Command.Seek>().size)
        assertTrue(distance(leader, follower) < 500.milliseconds)
        follower.pass(10.seconds)
        assertTogether(leader, follower)
        assertEquals(1, follower.wire.commands<Command.Seek>().size)
    }

    /** Nobody sees or hears it, and the state does not name a speed that nobody has chosen. */
    @Test
    fun aSmallGapIsClosedBySpeed() = runTest {
        val leader = playing()
        val follower = playing()
        for (gap in listOf(700.milliseconds, -700.milliseconds)) {
            follower.player.seekTo(leader.player.position() + gap)
            follower.pass(1.seconds)
            follower.wire.said.clear()
            follower.forgetStates()
            val job = follower.follow(leader)
            follower.pass(10.seconds)
            assertTrue(distance(leader, follower) in 100.milliseconds..400.milliseconds)
            follower.pass(10.seconds)
            assertTogether(leader, follower)
            assertEquals(emptyList(), follower.wire.commands<Command.Seek>())
            assertTrue(follower.states.all { it.speed == 1f && it.isPlaying })
            val rates = follower.wire.commands<Command.SetRate>().map { it.rate }
            assertTrue(rates.all { it in 0.949..1.051 }, "$rates")
            assertEquals(1.0, rates.last())
            job.cancel()
        }
    }

    @Test
    fun aLargeGapIsClosedByASeek() = runTest {
        val leader = playing()
        val follower = playing()
        follower.follow(leader)
        leader.player.seekTo(1.hours)
        follower.pass(1.seconds)
        assertTrue(distance(leader, follower) < 500.milliseconds)
        follower.pass(10.seconds)
        assertTogether(leader, follower)
        leader.player.setSpeed(2f)
        follower.pass(10.seconds)
        assertEquals(2f, follower.state.speed)
        assertTogether(leader, follower)
    }

    @Test
    fun itPlaysAndPausesWithTheLeader() = runTest {
        val leader = playing()
        val follower = playing()
        follower.follow(leader)
        follower.pass(1.seconds)
        leader.player.pause()
        follower.pass(1.seconds)
        assertEquals(PlaybackStatus.Paused(), follower.state.status)
        assertEquals(leader.player.position(), follower.player.position())
        leader.player.stepForward()
        follower.pass(1.seconds)
        assertEquals(leader.player.position(), follower.player.position())
        // Alone it would be somewhere else.
        follower.player.play()
        follower.pass(1.seconds)
        assertEquals(PlaybackStatus.Paused(), follower.state.status)
        assertEquals(leader.player.position(), follower.player.position())
        leader.player.play()
        follower.pass(10.seconds)
        assertEquals(PlaybackStatus.Playing, follower.state.status)
        assertTogether(leader, follower)
        leader.player.stop()
        follower.pass(1.seconds)
        assertEquals(PlaybackStatus.Paused(), follower.state.status)
    }

    @Test
    fun whoeverHasTheirOwnReasonToPauseIsLeftAlone() = runTest {
        val reasons =
            listOf<Simulation.() -> Unit>({ player.pause() }, { engine.unplugHeadphones() })
        for (pause in reasons) {
            val leader = playing()
            val follower = playing()
            val job = follower.follow(leader)
            follower.pass(1.seconds)
            follower.pause()
            follower.pass(1.minutes)
            val status = follower.state.status
            assertTrue(status is PlaybackStatus.Paused)
            // Whatever the leader does, it stays silent here.
            leader.player.seekTo(30.minutes)
            follower.pass(1.seconds)
            leader.player.pause()
            follower.pass(1.seconds)
            leader.player.play()
            follower.pass(1.minutes)
            assertEquals(status, follower.state.status)
            follower.player.play()
            follower.pass(15.seconds)
            assertEquals(PlaybackStatus.Playing, follower.state.status)
            assertTogether(leader, follower)
            job.cancel()
        }
    }

    @Test
    fun anInterruptionEndsAtTheRightPlace() = runTest {
        val leader = playing()
        val follower = playing()
        follower.follow(leader)
        follower.pass(1.seconds)
        follower.engine.interrupt(PauseReason.OtherApp)
        follower.pass(5.minutes)
        assertEquals(PlaybackStatus.Interrupted(PauseReason.OtherApp), follower.state.status)
        follower.engine.endInterruption()
        follower.pass(15.seconds)
        assertTogether(leader, follower)
        // The leader stops while the phone rings, so nothing begins after the call.
        follower.engine.interrupt(PauseReason.OtherApp)
        leader.player.pause()
        follower.pass(1.seconds)
        follower.engine.endInterruption()
        follower.pass(1.seconds)
        assertEquals(PlaybackStatus.Paused(), follower.state.status)
    }

    @Test
    fun itWaitsForTheSameItem() = runTest {
        val leader = playing()
        val follower = simulation()
        follower.follow(leader)
        follower.player.play(Media("other"))
        follower.pass(1.minutes)
        follower.wire.said.clear()
        leader.player.seekTo(1.hours)
        follower.pass(1.minutes)
        assertEquals(emptyList(), follower.wire.said)
        assertTrue(follower.state.isPlaying)
        follower.player.play(film)
        follower.pass(15.seconds)
        assertTogether(leader, follower)
    }

    /** Both have the same queue, so each goes on by itself. */
    @Test
    fun theNextItemComesForBoth() = runTest {
        val leader = playing()
        val follower = playing()
        follower.follow(leader)
        leader.player.seekTo(2.hours - 5.seconds)
        follower.pass(1.minutes)
        assertEquals("b", follower.state.media?.id)
        assertEquals("b", leader.state.media?.id)
        assertTogether(leader, follower)
    }

    /** Each seek takes longer than the gap that it closes. Without a limit there would be one after the other. */
    @Test
    fun aSlowConnectionGetsThereInTheEnd() = runTest {
        for (loadsIn in listOf(1.seconds, 3.seconds, 8.seconds)) {
            val leader = playing()
            val follower = simulation(loadsIn)
            follower.player.open(film)
            val job = follower.follow(leader)
            follower.pass(5.minutes)
            assertTogether(leader, follower)
            val seeks = follower.wire.commands<Command.Seek>().size
            assertTrue(seeks <= 3, "$seeks seeks with $loadsIn")
            job.cancel()
        }
    }

    @Test
    fun theClocksOfTheSoundMayDiffer() = runTest {
        val leader = playing(drift = 1.0001)
        val follower = playing(drift = 0.9999)
        follower.follow(leader)
        // The leader is a second ahead, and that takes a seek.
        follower.pass(5.seconds)
        follower.wire.said.clear()
        repeat(100) {
            follower.pass(1.minutes)
            assertTrue(distance(leader, follower) < 90.milliseconds, "${distance(leader, follower)} after $it minutes")
        }
        assertEquals(emptyList(), follower.wire.commands<Command.Seek>())
    }

    @Test
    fun nothingIsLeftOfItInTheEnd() = runTest {
        val leader = playing()
        val follower = playing()
        follower.player.seekTo(leader.player.position() + 700.milliseconds)
        val job = follower.follow(leader)
        follower.pass(3.seconds)
        assertTrue(follower.wire.commands<Command.SetRate>().last().rate < 1)
        job.cancel()
        follower.settle()
        assertEquals(1.0, follower.wire.commands<Command.SetRate>().last().rate)
        follower.wire.said.clear()
        leader.player.pause()
        follower.pass(1.minutes)
        assertEquals(emptyList(), follower.wire.said)
    }

    /** If the connection to the leader ends in peace, the last word counts. */
    @Test
    fun theLastWordCounts() = runTest {
        val follower = playing()
        val words = MutableSharedFlow<SharedPosition>()
        val _ = backgroundScope.launch { follower.player.follow(words) }
        follower.settle()
        words.emit(SharedPosition("a", 1.hours, follower.engine.clock.now(), 1f))
        follower.pass(10.minutes)
        assertTrue((follower.player.position() - 1.hours - 10.minutes).absoluteValue < 50.milliseconds)
    }

    private val film = Media("a")

    private fun TestScope.simulation(loadsIn: Duration = 100.milliseconds, drift: Double = 1.0): Simulation =
        Simulation(
            this,
            wire = {
                object : Wire(it) {
                    override fun position(number: Int): Long {
                        val position = super.position(number)
                        return if (position == Native.UNKNOWN) position else (position * drift).toLong()
                    }
                }
            },
        ) {
            SimulatedItem(duration = 2.hours, loadsIn = loadsIn)
        }

    private fun TestScope.playing(drift: Double = 1.0): Simulation {
        val simulation = simulation(drift = drift)
        simulation.player.play(listOf(film, Media("b")))
        simulation.pass(100.milliseconds + 1.seconds)
        return simulation
    }

    private fun Simulation.listen(): ArrayList<SharedPosition> {
        val told = ArrayList<SharedPosition>()
        val _ =
            scope.backgroundScope.launch(UnconfinedTestDispatcher(scope.testScheduler)) {
                player.sharedPosition().collect(told::add)
            }
        settle()
        return told
    }

    /** What the leader says needs a moment to get here. */
    @IgnorableReturnValue
    private fun Simulation.follow(leader: Simulation): Job =
        scope.backgroundScope.launch {
            player.follow(leader.player.sharedPosition().onEach { delay(150.milliseconds) })
        }

    private fun distance(one: Simulation, other: Simulation): Duration =
        (one.player.position() - other.player.position()).absoluteValue

    private fun assertTogether(one: Simulation, other: Simulation) {
        assertEquals(one.state.media, other.state.media)
        assertTrue(distance(one, other) <= 40.milliseconds, "${distance(one, other)}")
    }
}
