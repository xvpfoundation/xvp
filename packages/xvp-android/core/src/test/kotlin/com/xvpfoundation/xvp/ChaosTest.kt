package com.xvpfoundation.xvp

import kotlin.random.Random
import kotlin.random.nextInt
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest

/**
 * Here an app does what it likes: it calls the player from `onEvent` and from collectors, closes it in the middle of
 * something and goes on calling. Nobody can say what should be seen then, but some things always have to be true.
 */
@OptIn(ExperimentalCoroutinesApi::class, InternalXvpApi::class)
class ChaosTest {

    @Test
    fun whateverAnAppDoesThePlayerKeepsItsOrder() = runTest(timeout = 5.minutes) {
        // The log is full of what goes wrong in the app.
        withLogger({ _, _, _ -> }) {
            repeat(3000) { number ->
                val chaos = Chaos(this, Random(number))
                try {
                    chaos.run()
                } catch (error: Throwable) {
                    throw AssertionError("Chaos $number: ${error.message}\n${chaos.steps.joinToString("\n")}", error)
                }
            }
        }
    }
}

/** A command that somebody could give at any moment. */
@OptIn(InternalXvpApi::class)
internal fun randomCommand(random: Random): Pair<String, XvpPlayer.() -> Unit> {
    val items = List(random.nextInt(0..4)) { Media("abcdef".random(random).toString()) }
    val position = (random.nextInt(-10..100) * 10).milliseconds
    return when (random.nextInt(20)) {
        0 -> "play" to { play() }
        1 -> "pause" to { pause() }
        2 -> "togglePlay" to { togglePlay() }
        3 -> "next" to { next() }
        4 -> "previous" to { previous() }
        5 -> "skipTo" to { skipTo(1) }
        6 -> "seekTo $position" to { seekTo(position) }
        7 -> "seekBy $position" to { seekBy(position) }
        8 -> "stepForward" to { stepForward() }
        9 -> "stepBack" to { stepBack() }
        10 -> "open $items" to { open(items, 1) }
        11,
        12 -> "play $items" to { play(items) }
        13 -> "add $items" to { updateQueue { it.items + items } }
        14 -> "queue $items" to { updateQueue { items } }
        15 -> Repeat.entries.random(random).let { repeat -> "setRepeat $repeat" to { setRepeat(repeat) } }
        16 -> random.nextBoolean().let { isOn -> "setShuffled $isOn" to { setShuffled(isOn) } }
        17 -> "setSpeed" to { setSpeed(2f) }
        18 -> "setRepeatedRange" to { setRepeatedRange(position..position + 100.milliseconds) }
        else -> "stop" to { stop() }
    }
}

/** What happens to the device and to the network. */
@OptIn(InternalXvpApi::class)
internal fun randomEvent(random: Random): Pair<String, SimulatedEngine.() -> Unit> =
    when (random.nextInt(8)) {
        0 -> "stall" to { stall() }
        1 -> "disconnect" to { disconnect() }
        2,
        3 -> "recover" to { recover() }
        4 -> "interrupt" to { interrupt(PauseReason.OtherApp) }
        5 -> "endInterruption" to { endInterruption() }
        6 -> "unplugHeadphones" to { unplugHeadphones() }
        else -> "fail" to { fail(XvpException.Damaged("chaos")) }
    }

@OptIn(ExperimentalCoroutinesApi::class, InternalXvpApi::class)
private class Chaos(private val scope: TestScope, private val random: Random) {
    private val turns = Turns(random, StandardTestDispatcher(scope.testScheduler))
    private val life = CoroutineScope(Job())
    private val engine =
        SimulatedEngine(life, turns, scope.testScheduler.timeSource) {
            SimulatedItem(
                duration = (random.nextInt(1..20) * 50).milliseconds.takeIf { random.nextInt(8) > 0 },
                loadsIn = (random.nextInt(0..3) * 20).milliseconds,
                error = XvpException.Damaged("item").takeIf { random.nextInt(6) == 0 },
            )
        }
    private val phases = HashMap<Int, News.Status.Phase>()
    private val listener =
        object : PlayerEngine.Listener {
            override fun onNews(news: News) {
                if (news is News.Status) phases[news.item] = news.phase
            }

            override fun onFailed(item: Int, number: Int, error: XvpException) = Unit

            override fun onRecovered(item: Int, error: XvpException) = Unit

            override fun onUseless(news: News.Useless, error: XvpException) = Unit

            override fun onHeld(reason: PauseReason?) = Unit

            override fun onStopped(wish: Int, reason: PauseReason) = Unit

            override fun onAudioDeviceLost() = Unit
        }
    private val wire = LateWire(engine, turns, listener)
    private val events = ArrayList<PlayerEvent>()

    /** So often somebody calls from inside of something. Otherwise it could go on for ever. */
    private var interruptions = 20

    /** Those who wait for an answer, and may lose their patience at any moment. */
    private val waiting = ArrayList<Job>()
    private val readers = ArrayList<Job>()

    /** It is slow, and sometimes it fails. */
    private val store =
        object : ResumeStore {
            override suspend fun load(mediaId: String): Duration? {
                work()
                return 100.milliseconds.takeIf { mediaId == "a" }
            }

            override suspend fun save(mediaId: String, position: Duration?, duration: Duration?) = work()

            private suspend fun work() {
                if (random.nextInt(4) == 0) delay((random.nextInt(1..5) * 20).milliseconds)
                check(random.nextInt(8) > 0) { "The store has failed" }
            }
        }

    private val player =
        XvpPlayer(
            PlayerCore(
                wire,
                PlaybackPreferences(skipsFailedItems = random.nextBoolean()),
                store.takeIf { random.nextBoolean() },
                onEvent = {
                    events += it
                    interrupt("event")
                    check(random.nextInt(8) > 0) { "The app has failed" }
                },
                engine.interpreter,
                random,
            )
        )
    private var isClosed = false

    val steps = ArrayList<String>()

    fun run() {
        // These run at once, inside of the command that has changed something.
        val _ = life.launch(Dispatchers.Unconfined) { player.state.collect { interrupt("state") } }
        val _ = life.launch(Dispatchers.Unconfined) { player.cues.collect { interrupt("cues") } }
        val _ = life.launch(Dispatchers.Unconfined) { player.progress(50.milliseconds).collect { interrupt("progress") } }
        repeat(random.nextInt(5..60)) {
            when (random.nextInt(10)) {
                0,
                1 -> {
                    val (name, event) = randomEvent(random)
                    steps += name
                    engine.event()
                }
                2,
                3 -> pass(random.nextInt(1..10))
                4 -> if (random.nextInt(20) == 0) close() else (waiting + readers).randomOrNull(random)?.cancel()
                5 ->
                    if (random.nextBoolean()) waiting += life.launch(turns) { player.awaitReady() }
                    else readers += life.launch(turns) { val _ = player.thumbnail(100.milliseconds) }
                else -> say("")
            }
            repeat(random.nextInt(6)) { turns.runOne() }
        }
        turns.runAll()
        lookAround()
        close()
        turns.runAll()
        lookBack()
        assertTrue((waiting + readers).all { it.isCompleted }, "Somebody still waits for a closed player")
        life.cancel()
    }

    private fun interrupt(place: String) {
        if (interruptions == 0 || random.nextInt(8) > 0) return
        interruptions--
        if (random.nextInt(50) == 0) close() else say(" inside of $place")
    }

    private fun say(place: String) {
        val (name, command) = randomCommand(random)
        steps += "$name$place"
        player.command()
    }

    private fun close() {
        steps += "close"
        player.close()
        isClosed = true
        assertEquals(PlayerState(), player.state.value)
        assertEquals(Duration.ZERO, player.position())
    }

    private fun pass(count: Int) {
        steps += "pass"
        repeat(count) {
            scope.advanceTimeBy(20.milliseconds)
            scope.runCurrent()
            repeat(random.nextInt(4)) { turns.runOne() }
        }
    }

    /** Everybody has heard everything, so player and engine agree. */
    private fun lookAround() {
        val state = player.state.value
        val isAtRest = state.error != null || state.status == PlaybackStatus.Ended || state.isReady && !state.isSeeking
        if (isClosed || isAtRest) assertTrue(waiting.all { it.isCompleted }, "Somebody waits for nothing")
        if (isClosed) return assertEquals(PlayerState(), state)
        val open = wire.open ?: return
        assertEquals(state.media?.id, open.media.id)
        val phase = phases[open.opening.item]
        when (state.status) {
            PlaybackStatus.Idle -> assertEquals(null, state.media)
            // Perhaps it is just at a seek or at the border between two items.
            PlaybackStatus.Playing ->
                assertTrue(
                    phase in
                        setOf(
                            null,
                            News.Status.Phase.Loading,
                            News.Status.Phase.Playing,
                            News.Status.Phase.Buffering,
                        )
                )
            PlaybackStatus.Loading -> assertTrue(phase == null || phase == News.Status.Phase.Loading)
            PlaybackStatus.Buffering -> assertEquals(News.Status.Phase.Buffering, phase)
            is PlaybackStatus.Reconnecting -> assertEquals(News.Status.Phase.Reconnecting, phase)
            PlaybackStatus.Ended -> assertTrue(phase == News.Status.Phase.Ended || phase == News.Status.Phase.Failed)
            is PlaybackStatus.Failed -> assertEquals(News.Status.Phase.Failed, phase)
            is PlaybackStatus.Interrupted -> assertTrue(phase != News.Status.Phase.Playing)
            is PlaybackStatus.Paused -> assertTrue(phase != News.Status.Phase.Playing && phase != News.Status.Phase.Buffering)
        }
    }

    private fun lookBack() {
        // The engine compares numbers, so a later command has a larger one. An item that was prepared has its own.
        val prepared = wire.said.mapNotNull { (it as? Wire.Prepare)?.opening?.item }.toSet()
        val moves =
            wire.said.mapNotNull {
                when (it) {
                    is Wire.Open -> it.opening.item.takeIf { item -> item !in prepared }
                    is Wire.Prepare -> it.opening.item
                    is Wire.Send ->
                        when (val command = it.command) {
                            is Command.Seek -> command.number
                            is Command.Step -> command.number
                            is Command.Follow -> command.number
                            else -> null
                        }
                    else -> null
                }
            }
        assertEquals(moves.sorted().distinct(), moves)
        val wishes = wire.said.mapNotNull { (it as? Wire.Play)?.wish }
        assertEquals(wishes.indices.map { it + 1 }, wishes)
        // Nothing comes after the end.
        assertEquals(Wire.Close, wire.said.last())
        assertEquals(1, wire.said.count { it == Wire.Close })
        val finished = events.indices.filter { events[it] is PlayerEvent.Finished }
        for ((at, event) in events.withIndex()) {
            if (event !is PlayerEvent.Started) continue
            val end = finished.first { it > at }
            assertEquals(event.media.id, events[end].media.id)
            assertTrue(events.subList(at + 1, end).none { it is PlayerEvent.Started }, "Two items at once")
        }
        assertTrue(events.isEmpty() || events.last() is PlayerEvent.Finished)
    }
}
