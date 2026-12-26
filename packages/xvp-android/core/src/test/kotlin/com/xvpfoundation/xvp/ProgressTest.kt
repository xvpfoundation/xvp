package com.xvpfoundation.xvp

import java.util.concurrent.CountDownLatch
import kotlin.concurrent.thread
import kotlin.random.Random
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest

@OptIn(ExperimentalCoroutinesApi::class, InternalXvpApi::class)
class ProgressTest {

    // Asking for it

    @Test
    fun allOfItBelongsToOneMoment() = runTest {
        val simulation = playing()
        simulation.pass(4.seconds)
        val progress = simulation.player.progress()
        assertEquals("a", progress.media?.id)
        assertEquals(5.seconds, progress.position)
        assertEquals(0.seconds..10.minutes, progress.range)
        assertEquals(listOf(0.seconds..15.seconds), progress.buffered)
        assertEquals(null, progress.liveEdge)
        assertEquals(null, progress.adPosition)
    }

    @Test
    fun aClipHasTheTimesOfItsMedia() = runTest {
        val simulation = Simulation(this)
        simulation.player.play(Media("a", clip = 1.minutes..2.minutes))
        simulation.pass(100.milliseconds + 30.seconds)
        assertEquals(1.minutes..2.minutes, simulation.player.progress().range)
        assertEquals(90.seconds, simulation.player.progress().position)
        assertEquals(10.minutes, simulation.state.duration)
        simulation.pass(1.minutes)
        assertEquals(PlaybackStatus.Ended, simulation.state.status)
        assertEquals(2.minutes, simulation.player.position())
    }

    @Test
    fun aLiveStreamHasAnEdgeAndADate() = runTest {
        val simulation = Simulation(this) { SimulatedItem(duration = null) }
        simulation.player.play(Media("a"))
        simulation.pass(100.milliseconds)
        simulation.player.core.onNews(News.Date(1, 1_000.seconds))
        val progress = simulation.player.progress()
        assertTrue(simulation.state.isLive)
        assertEquals(progress.range.endInclusive - 10.seconds, progress.liveEdge)
        assertEquals(Instant.fromEpochSeconds(1_000), progress.startDate)
        // The window moves on, and so do its ends.
        simulation.pass(10.seconds)
        assertEquals(progress.range.endInclusive + 10.seconds, simulation.player.progress().range.endInclusive)
    }

    /** With the one of the next item, a bar would jump to the start before the old title is gone. */
    @Test
    fun theOldPositionGoesWithTheOldItem() = runTest {
        val simulation = playing()
        simulation.player.next()
        assertEquals(Media("b"), simulation.state.media)
        assertEquals(Duration.ZERO, simulation.player.position())
        assertEquals(Media("b"), simulation.player.progress().media)
        assertEquals(Duration.ZERO, simulation.player.progress().position)
        assertEquals(emptyList(), simulation.player.progress().buffered)
    }

    /** The engine has not heard of the seek yet, but what is loaded is loaded. */
    @Test
    fun theBufferDoesNotFlickerWithASeek() = runTest {
        val simulation = playing()
        simulation.player.seekTo(5.seconds)
        assertEquals(5.seconds, simulation.player.position())
        assertEquals(listOf(0.seconds..11.seconds), simulation.player.progress().buffered)
    }

    // Listening to it

    @Test
    fun itComesAtOnceAndWithEachStep() = runTest {
        val simulation = playing()
        simulation.pass(500.milliseconds)
        val seen = simulation.listen(1.seconds)
        simulation.pass(3.seconds)
        assertEquals(listOf(1500, 2000, 3000, 4000), seen.map { it.position.inWholeMilliseconds.toInt() })
    }

    @Test
    fun aFasterFilmTakesItsStepsFaster() = runTest {
        val simulation = playing()
        val seen = simulation.listen(1.seconds)
        simulation.player.setSpeed(2f)
        simulation.pass(2.seconds)
        assertEquals(listOf(1, 2, 3, 4, 5), seen.map { it.position.inWholeSeconds.toInt() })
    }

    @Test
    fun itComesWithEachSeekAndEachItem() = runTest {
        val simulation = playing()
        val seen = simulation.listen(1.minutes)
        simulation.player.pause()
        simulation.settle()
        seen.clear()
        simulation.player.seekTo(5.minutes)
        simulation.settle()
        assertEquals(listOf(5.minutes), seen.map { it.position })
        // To the same place once more. A bar that a finger has moved wants to hear that, too.
        simulation.player.seekTo(5.minutes)
        simulation.settle()
        assertEquals(listOf(5.minutes, 5.minutes), seen.map { it.position })
        seen.clear()
        simulation.player.next()
        simulation.settle()
        assertEquals("b", seen.single().media?.id)
    }

    @Test
    fun itIsSilentWhileNothingMoves() = runTest {
        val simulation = playing()
        val seen = simulation.listen(1.seconds)
        simulation.player.pause()
        simulation.settle()
        seen.clear()
        simulation.pass(1.hours)
        assertEquals(emptyList(), seen)
        simulation.player.play()
        simulation.pass(2.seconds)
        assertEquals(2, seen.size)
    }

    /** The controls count an ad down with this. */
    @Test
    fun itFollowsAnAdWhileTheFilmStandsStill() = runTest {
        val simulation = playing()
        simulation.player.setSpeed(2f)
        simulation.pass(1.seconds)
        val seen = simulation.listen(1.seconds)
        seen.clear()
        simulation.engine.showAd(Ad("ad", duration = 4.seconds))
        simulation.pass(3.5.seconds)
        assertEquals(List(4) { it.seconds }, seen.map { it.adPosition })
        assertTrue(seen.all { it.position == 3.seconds }, "$seen")
        seen.clear()
        simulation.player.pause()
        simulation.pass(10.seconds)
        assertEquals(3.5.seconds, simulation.player.progress().adPosition)
        simulation.player.play()
        simulation.engine.showAd(null)
        simulation.settle()
        assertEquals(null, seen.last().adPosition)
        simulation.pass(1.seconds)
        assertEquals(5.seconds, seen.last().position)
    }

    /** The film can wait right before one of its steps. */
    @Test
    fun itSleepsInAnAdAsLongAsInAFilm() = runTest {
        var asked = 0
        val began = testScheduler.timeSource.markNow()
        val _ = backgroundScope.launch {
            val motions = MutableStateFlow(Motion(ad = Ad("ad"), speed = 1f))
            val progress = {
                asked++
                Progress(position = 4_999.milliseconds, adPosition = began.elapsedNow())
            }
            progressOf(motions, 1.seconds, progress).collect {}
        }
        advanceTimeBy(10.seconds)
        assertTrue(asked in 10..11, "It has asked $asked times")
    }

    @Test
    fun aStepIsNotTooShort() = runTest {
        val simulation = playing()
        for (every in listOf(Duration.ZERO, -1.seconds, 1.milliseconds)) {
            val seen = simulation.listen(every)
            simulation.pass(1.seconds)
            assertEquals(21, seen.size)
        }
    }

    // What it costs

    /**
     * An app asks for each picture, 120 times a second. The garbage of that would cost it pictures. A simulated engine
     * makes some, so this one only says a number.
     */
    @Test
    fun askingForThePositionMakesNoObject() = runTest {
        val simulation =
            Simulation(
                this,
                wire = {
                    object : Wire(it) {
                        override fun position(number: Int): Long = 5_000_000_000
                    }
                },
            )
        val player = simulation.player
        player.play(Media("a", clip = 1.seconds..1.minutes))
        simulation.pass(1.seconds)
        assertTrue(simulation.state.isPlaying)
        var sum = Duration.ZERO
        val ask = { repeat(100_000) { sum += player.position() } }
        ask()
        assertTrue(bytesOf(ask) < 1_000, "position() makes objects")
        assertEquals(5.seconds * 200_000, sum)
        // This shows that somebody would have noticed.
        assertTrue(bytesOf { repeat(100_000) { sum += player.progress().position } } > 1_000_000)
    }

    /** Only the JVM of a computer counts that, and the classes of Android do not know it. */
    private fun bytesOf(block: () -> Unit): Long {
        val threads = Class.forName("java.lang.management.ManagementFactory").getMethod("getThreadMXBean").invoke(null)
        val count = Class.forName("com.sun.management.ThreadMXBean").getMethod("getCurrentThreadAllocatedBytes")
        val before = count.invoke(threads) as Long
        block()
        return count.invoke(threads) as Long - before
    }

    /** An engine that needs a while for a command holds up other commands, but nobody who draws. */
    @Test
    fun askingForThePositionWaitsForNobody() = runTest {
        val isBusy = CountDownLatch(1)
        val mayGoOn = CountDownLatch(1)
        val simulation =
            Simulation(
                this,
                wire = {
                    object : Wire(it) {
                        override fun send(command: Command) {
                            if (command == Command.SetRate(2.0)) {
                                isBusy.countDown()
                                mayGoOn.await()
                            }
                            super.send(command)
                        }
                    }
                },
            )
        simulation.player.play(Media("a"))
        simulation.pass(100.milliseconds + 1.seconds)
        val slow = thread { simulation.player.setSpeed(2f) }
        isBusy.await()
        // Would one of these wait, the test would never end.
        assertEquals(1.seconds, simulation.player.position())
        assertEquals(1.seconds, simulation.player.progress().position)
        assertTrue(simulation.state.isPlaying)
        assertEquals(1f, simulation.state.speed)
        assertEquals(emptyList(), simulation.player.cues.value)
        mayGoOn.countDown()
        slow.join()
        assertEquals(2f, simulation.state.speed)
    }

    private val store =
        object : ResumeStore {
            override suspend fun load(mediaId: String): Duration? = null

            override suspend fun save(mediaId: String, position: Duration?, duration: Duration?) = Unit
        }

    /** The film knows where it is, and nobody has to look after it. Only the store wants to know that now and then. */
    @Test
    fun aPlayerThatPlaysHardlyEverWakesUp() = runTest {
        for ((store, most) in listOf(null to 0, store to 6)) {
            val turns = Turns(Random(0), StandardTestDispatcher(testScheduler))
            val engine = SimulatedEngine(backgroundScope, turns, testScheduler.timeSource) { SimulatedItem(2.hours) }
            val player = XvpPlayer(PlayerCore(engine, resumeStore = store))
            val _ = backgroundScope.launch(turns) { player.state.collect {} }
            player.play(Media("a"))
            turns.runAll()
            repeat(10) {
                advanceTimeBy(1.seconds)
                runCurrent()
                turns.runAll()
            }
            assertEquals(PlaybackStatus.Playing, player.state.value.status)
            repeat(10) { minute ->
                var count = 0
                repeat(600) {
                    advanceTimeBy(100.milliseconds)
                    runCurrent()
                    if (turns.runOne()) count++
                    turns.runAll()
                }
                assertTrue(count <= most, "It wakes up $count times in minute $minute")
            }
            player.close()
            turns.runAll()
        }
    }

    /** A phone in a pocket has to sleep. */
    @Test
    fun aPausedPlayerDoesNothingAtAll() = runTest {
        val turns = Turns(Random(0), StandardTestDispatcher(testScheduler))
        val engine = SimulatedEngine(backgroundScope, turns, testScheduler.timeSource)
        val player = XvpPlayer(PlayerCore(engine, resumeStore = store))
        fun pass(time: Duration) {
            advanceTimeBy(time)
            runCurrent()
            turns.runAll()
        }
        val _ = backgroundScope.launch(turns) { player.state.collect {} }
        val _ = backgroundScope.launch(turns) { player.progress(1.seconds).collect {} }
        player.play(listOf(Media("a"), Media("b")))
        turns.runAll()
        pass(100.milliseconds)
        pass(5.seconds)
        assertEquals(PlaybackStatus.Playing, player.state.value.status)
        player.seekTo(1.minutes)
        player.pause()
        turns.runAll()
        pass(1.seconds) // until the last seek is there
        assertEquals(PlaybackStatus.Paused(), player.state.value.status)
        repeat(100) {
            advanceTimeBy(1.minutes)
            runCurrent()
            assertFalse(turns.runOne(), "Something has woken up")
        }
    }

    private fun Simulation.listen(every: Duration): ArrayList<Progress> {
        val seen = ArrayList<Progress>()
        val _ = scope.backgroundScope.launch { player.progress(every).collect(seen::add) }
        settle()
        return seen
    }

    private fun TestScope.playing(): Simulation {
        val simulation = Simulation(this)
        simulation.player.play(listOf(Media("a"), Media("b")))
        simulation.pass(100.milliseconds + 1.seconds)
        return simulation
    }
}
