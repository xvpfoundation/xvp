package com.xvpfoundation.xvp

import kotlin.random.Random
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent

/**
 * A player on a [SimulatedEngine], for the tests of the core. It can do more than the one that apps get: it hears what the
 * player says to the engine, and it can set what only the constructor takes.
 */
@OptIn(ExperimentalCoroutinesApi::class, InternalXvpApi::class)
internal class Simulation(
    val scope: TestScope,
    preferences: PlaybackPreferences = PlaybackPreferences(),
    resumeStore: ResumeStore? = null,
    random: Random = Random(0),
    onEvent: Simulation.(PlayerEvent) -> Unit = {},
    wire: (PlayerEngine) -> Wire = ::Wire,
    catalog: (Media) -> SimulatedItem = { SimulatedItem() },
) {
    val engine =
        SimulatedEngine(
            scope.backgroundScope,
            StandardTestDispatcher(scope.testScheduler),
            scope.testScheduler.timeSource,
            scope.testScheduler.currentTime.milliseconds,
            catalog,
        )
    val wire = wire(engine)
    val events = ArrayList<PlayerEvent>()

    private val core =
        PlayerCore(
            this.wire,
            preferences,
            resumeStore,
            onEvent = {
                events += it
                onEvent(it)
            },
            engine.interpreter,
            random,
        )
    val player = XvpPlayer(core)

    /** All that a screen has seen, without a gap. */
    val states = ArrayList<PlayerState>()

    val state: PlayerState
        get() = player.state.value

    init {
        val _ = scope.backgroundScope.launch(UnconfinedTestDispatcher(scope.testScheduler)) { player.state.collect(states::add) }
        val _ = scope.backgroundScope.coroutineContext.job.invokeOnCompletion { player.close() }
    }

    /** Everything that is to happen now has happened. */
    fun settle(): Unit = scope.runCurrent()

    /** Time passes, and what happens at its end has happened. */
    fun pass(time: Duration) {
        scope.advanceTimeBy(time)
        scope.runCurrent()
    }

    /** Starts to listen anew. */
    fun forgetStates() {
        states.clear()
        states += state
    }

    /** The statuses since then, without repetitions. */
    fun statuses(): List<PlaybackStatus> =
        states.map { it.status }.fold(ArrayList()) { all, next -> all.apply { if (lastOrNull() != next) add(next) } }
}
