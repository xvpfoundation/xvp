package com.xvpfoundation.xvp

import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlin.coroutines.CoroutineContext
import kotlin.random.Random
import kotlin.random.nextInt
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull

/** Several threads call at the same time, in real time. What goes wrong here goes wrong only now and then. */
@OptIn(InternalXvpApi::class)
class ThreadsTest {

    private val life = CoroutineScope(Job())
    private val engine =
        SimulatedEngine(life, Dispatchers.Default, TimeSource.Monotonic) {
            SimulatedItem(duration = Random.nextInt(20..200).milliseconds, loadsIn = Random.nextInt(0..5).milliseconds)
        }
    private val wire = Wire(engine)
    private val events = ConcurrentLinkedQueue<PlayerEvent>()
    private val player = XvpPlayer(PlayerCore(wire, onEvent = events::add, interpreter = engine.interpreter))

    private val mistakes = ConcurrentLinkedQueue<Throwable>()
    private val before = Thread.getDefaultUncaughtExceptionHandler()

    @BeforeTest
    fun hearOfMistakes() = Thread.setDefaultUncaughtExceptionHandler { _, error -> mistakes += error }

    @AfterTest
    fun end() {
        Thread.setDefaultUncaughtExceptionHandler(before)
        life.cancel()
        mistakes.firstOrNull()?.let { throw AssertionError("On another thread", it) }
    }

    /** Runs all of [work] over and over, each on a thread of its own. */
    private fun together(time: Duration, vararg work: () -> Unit) {
        val isOver = AtomicBoolean()
        val threads = work.map { thread { while (!isOver.get()) it() } }
        Thread.sleep(time.inWholeMilliseconds)
        isOver.set(true)
        threads.forEach { it.join() }
    }

    private fun anyCommand(random: Random): () -> Unit = {
        val (_, command) = randomCommand(random)
        player.command()
        if (random.nextInt(4) == 0) Thread.sleep(1)
    }

    /** Sees a volume that only grows. */
    private class Viewer {
        private var last = 0f
        private var count = 0
        private var isInOrder = true

        fun see(state: PlayerState) {
            if (state.volume < last) isInOrder = false
            if (state.volume > last) count++
            last = state.volume
        }

        fun check() {
            assertTrue(isInOrder)
            assertTrue(count > 100)
        }
    }

    @Test
    fun aStateIsNeverOlderThanTheOneBefore() {
        var volume = 0
        player.setVolume(0f)
        val (inside, outside, reader) = List(3) { Viewer() }
        // The first one runs inside of the commands, whichever thread they come from.
        val _ = life.launch(Dispatchers.Unconfined) { player.state.collect(inside::see) }
        val _ = life.launch(Dispatchers.Default) { player.state.collect(outside::see) }
        together(
            1.seconds,
            { player.setVolume(++volume / 1_000_000f) },
            { reader.see(player.state.value) },
            anyCommand(Random(1)),
            anyCommand(Random(2)),
        )
        for (viewer in listOf(inside, outside, reader)) viewer.check()
        assertEquals(volume / 1_000_000f, player.state.value.volume)
        player.close()
    }

    @Test
    fun theEngineHearsEverythingInTheOrderInWhichItHappened() {
        val random = Random(3)
        together(
            1.seconds,
            { player.setSpeed(Random.nextInt(25..400) / 100f) },
            { player.setSpeed(Random.nextInt(25..400) / 100f) },
            { if (Random.nextBoolean()) player.play() else player.pause() },
            { if (Random.nextBoolean()) player.play() else player.pause() },
            anyCommand(random),
            {
                val (_, event) = randomEvent(random)
                engine.event()
                Thread.sleep(3)
            },
        )
        engine.endInterruption()
        engine.recover()
        val speed = wire.commands<Command.SetRate>().last().rate
        assertEquals(speed.toFloat(), player.state.value.speed)
        val wishes = synchronized(wire.said) { wire.said.mapNotNull { (it as? Wire.Play)?.wish } }
        assertEquals(wishes.indices.map { it + 1 }, wishes)
        // After all of that it still works.
        player.setRepeat(Repeat.Off)
        player.stop()
        player.setSpeed(1f)
        player.play(Media("last"))
        runBlocking { withTimeout(10.seconds) { assertTrue(player.awaitReady()) } }
        assertEquals("last", player.state.value.media?.id)
        player.close()
    }

    @Test
    fun itCanBeClosedInTheMiddleOfEverything() = runBlocking {
        val random = Random(4)
        val work = listOf(anyCommand(random), anyCommand(Random(5)), anyCommand(Random(6)))
        val isOver = AtomicBoolean()
        val threads = work.map { thread { while (!isOver.get()) it() } }
        // Some lose their patience, and some wait until it is closed.
        val readers =
            List(20) { number ->
                life.launch(Dispatchers.Default) {
                    val patience = if (number < 10) Random.nextInt(1..5).milliseconds else 1.minutes
                    do {
                        val _ = withTimeoutOrNull(patience) { player.awaitReady() }
                        val _ = withTimeoutOrNull(patience) { player.thumbnail(10.milliseconds) }
                    } while (player.state.value != PlayerState())
                }
            }
        Thread.sleep(200)
        withLogger({ _, _, _ -> }) {
            player.close()
            assertEquals(PlayerState(), player.state.value)
            withTimeout(10.seconds) { player.awaitClosed() }
            withTimeout(10.seconds) { readers.joinAll() }
            val count = events.size
            Thread.sleep(50)
            isOver.set(true)
            threads.forEach { it.join() }
            assertEquals(PlayerState(), player.state.value)
            // Whoever has waited for the end has heard of everything.
            assertEquals(count, events.size)
            assertEquals(Wire.Close, wire.said.last())
        }
    }

    /** Is in all places where code of an app runs, and looks there whether another thread can reach the player. */
    private inner class Visitor : ResumeStore {
        val places = ConcurrentLinkedQueue<String>()

        private val core =
            PlayerCore(engine, resumeStore = this, onEvent = { visit("onEvent") }, interpreter = engine.interpreter)

        val player = XvpPlayer(core)

        fun visit(place: String) {
            places += place
            val other = thread { val _ = core.statistics() }
            other.join(5_000)
            if (other.isAlive) mistakes += AssertionError("The lock is taken in $place")
        }

        override suspend fun load(mediaId: String): Duration? {
            visit("load")
            return null
        }

        override suspend fun save(mediaId: String, position: Duration?, duration: Duration?) = visit("save")
    }

    /** An app may do anything there, also wait for a thread that needs the player. */
    @Test
    fun noCodeOfAnAppRunsUnderTheLock() {
        val visitor = Visitor()
        val player = visitor.player
        val visit = visitor::visit
        withLogger({ _, _, _ -> visit("log") }) {
            val _ = life.launch(Dispatchers.Unconfined) { player.state.collect { visit("state") } }
            val _ = life.launch(Dispatchers.Unconfined) { player.cues.collect { visit("cues") } }
            val _ = life.launch(Dispatchers.Unconfined) { player.progress(50.milliseconds).collect { visit("progress") } }
            player.updateQueue { queue -> queue.items + Media("a").also { visit("updateQueue") } }
            player.updatePreferences { it.copy(maxHeight = 720).also { visit("updatePreferences") } }
            player.play()
            runBlocking { withTimeout(10.seconds) { assertTrue(player.awaitReady()) } }
            engine.showCues(listOf(Cue("Hallo", 0.seconds, 1.seconds)))
            player.pause()
            player.close()
            player.play()
            runBlocking { withTimeout(10.seconds) { player.awaitClosed() } }
        }
        val places =
            setOf("load", "save", "onEvent", "log", "state", "cues", "progress", "updateQueue", "updatePreferences")
        assertEquals(places, visitor.places.toSet())
    }

    /** The thread of the events can be faster than the one that has changed something. */
    @Test
    fun theStateIsAsNewAsTheEvent() {
        val thread = Executors.newSingleThreadExecutor()
        val hasty =
            object : CoroutineDispatcher() {
                override fun dispatch(context: CoroutineContext, block: Runnable) {
                    thread.execute(block)
                    // Whoever has to wait for nobody is done before the caller goes on.
                    Thread.sleep(20)
                }
            }
        val app = Listener(SimulatedEngine(life, hasty, TimeSource.Monotonic))
        app.player.play(Media("a"))
        assertEquals("Started a, now a", app.next())
        app.player.play(Media("b"))
        assertEquals("Finished a, now b", app.next())
        assertEquals("Started b, now b", app.next())
        app.player.close()
        assertEquals("Finished b, now null", app.next())
        thread.shutdown()
    }

    /** Writes down what is to be seen when it hears of something. */
    private class Listener(engine: PlayerEngine) {
        private val seen = LinkedBlockingQueue<String>()
        val player: XvpPlayer = XvpPlayer(PlayerCore(engine, onEvent = ::hear))

        fun next(): String? = seen.poll(10, TimeUnit.SECONDS)

        private fun hear(event: PlayerEvent) {
            seen += "${event::class.simpleName} ${event.media.id}, now ${player.state.value.media?.id}"
        }
    }

    /** What an app reads while it draws belongs together, whatever happens. */
    @Test
    fun aPositionIsAlwaysInItsRange() {
        val random = Random(7)
        together(
            1.seconds,
            anyCommand(random),
            anyCommand(Random(8)),
            {
                val progress = player.progress()
                if (progress.range.endInclusive > Duration.ZERO) assertTrue(progress.position in progress.range, "$progress")
            },
            {
                assertTrue(player.position() >= Duration.ZERO)
                assertTrue(player.statistics().played >= Duration.ZERO)
                assertTrue(player.report().isNotEmpty())
            },
        )
        player.close()
    }
}
