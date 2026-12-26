package com.xvpfoundation.xvp

import com.xvpfoundation.xvp.PlaybackStatus.Loading
import com.xvpfoundation.xvp.PlaybackStatus.Playing
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest

/** What a [ResumeStore] hears, and what a player does with its answers. */
@OptIn(InternalXvpApi::class)
class ResumeTest {

    /** Remembers everything, as slowly as a test wants. */
    private class Store(vararg places: Pair<String, Duration>) : ResumeStore {
        val places = hashMapOf(*places)
        val calls = ArrayList<String>()
        val durations = HashMap<String, Duration?>()
        var slowness = Duration.ZERO
        private var isBusy = false

        override suspend fun load(mediaId: String): Duration? = call("load $mediaId") { places[mediaId] }

        override suspend fun save(mediaId: String, position: Duration?, duration: Duration?) =
            call("save $mediaId $position") {
                durations[mediaId] = duration
                if (position == null) places -= mediaId else places[mediaId] = position
            }

        private suspend fun <T> call(name: String, answer: () -> T): T {
            check(!isBusy) { "One call comes after the other, but $name comes in between" }
            isBusy = true
            calls += name
            try {
                delay(slowness)
                return answer()
            } finally {
                isBusy = false
            }
        }
    }

    @Test
    fun anItemBeginsWhereTheViewerHasStopped() = runTest {
        val store = Store("a" to 5.minutes)
        val simulation = Simulation(this, resumeStore = store)
        simulation.player.play(Media("a"))
        assertEquals(Loading, simulation.state.status)
        // A timeline must not jump once the first picture is there.
        simulation.pass(50.milliseconds)
        assertEquals(5.minutes, simulation.player.position())
        simulation.pass(50.milliseconds)
        assertEquals(5.minutes, simulation.player.position())
        assertEquals(Playing, simulation.state.status)
        // It was never loaded from its beginning.
        assertEquals(listOf(5.minutes), simulation.wire.said.filterIsInstance<Wire.Open>().map { it.opening.start })
    }

    @Test
    fun whatTheAppSaysCountsMore() = runTest {
        val store = Store("a" to 5.minutes)
        val simulation = Simulation(this, resumeStore = store)
        simulation.player.play(Media("a", start = 1.minutes))
        simulation.pass(100.milliseconds)
        assertEquals(1.minutes, simulation.player.position())
        assertTrue(store.calls.none { it.startsWith("load") })
    }

    @Test
    fun aPlaceOutsideOfAClipDoesNotCount() = runTest {
        val simulation = Simulation(this, resumeStore = Store("a" to 5.minutes))
        simulation.player.play(Media("a", clip = 10.seconds..20.seconds))
        simulation.pass(100.milliseconds)
        assertEquals(10.seconds, simulation.player.position())
    }

    @Test
    fun theStoreHearsOfPausesSeeksAndDepartures() = runTest {
        val store = Store()
        val simulation = playing(store)
        store.calls.clear()
        simulation.player.pause()
        simulation.settle()
        // Nobody looks for the first second.
        assertEquals(listOf("save a 0s"), store.calls)
        simulation.player.seekTo(2.minutes)
        simulation.pass(100.milliseconds)
        assertEquals("save a 2m", store.calls.last())
        simulation.player.play()
        simulation.pass(1.seconds)
        simulation.player.next()
        simulation.settle()
        // It has asked for the next one long before.
        assertEquals(listOf("save a 0s", "save a 2m", "save a 2m 1s"), store.calls)
    }

    @Test
    fun theStoreHearsNowAndThenWhileItPlays() = runTest {
        val store = Store()
        val simulation = playing(store)
        store.calls.clear()
        simulation.pass(59.seconds)
        assertEquals(6, store.calls.size)
        simulation.player.pause()
        simulation.settle()
        store.calls.clear()
        // Nothing changes while nobody plays.
        simulation.pass(1.hours)
        assertEquals(emptyList(), store.calls)
    }

    @Test
    fun theStoreHearsHowLongAnItemIs() = runTest {
        val store = Store()
        val simulation = playing(store)
        val duration = checkNotNull(simulation.state.duration)
        simulation.player.pause()
        simulation.settle()
        assertEquals(duration, store.durations["a"])
        // Also at the end, when there is no position any more.
        store.durations.clear()
        simulation.player.play()
        simulation.pass(duration)
        assertTrue("save a null" in store.calls)
        assertEquals(duration, store.durations["a"])
    }

    @Test
    fun whatWasSeenToItsEndBeginsAtItsBeginning() = runTest {
        val store = Store()
        val simulation = playing(store)
        simulation.player.setRepeat(Repeat.All)
        simulation.pass(9.minutes + 59.seconds)
        assertTrue("save a null" in store.calls)
        assertEquals("b", simulation.state.media?.id)
        assertFalse("a" in store.places)
        simulation.pass(10.minutes)
        assertEquals("a", simulation.state.media?.id)
        assertEquals(Duration.ZERO, simulation.player.position())
    }

    @Test
    fun whoeverLeavesInTheClosingCreditsHasSeenTheFilm() = runTest {
        val store = Store()
        val simulation = Simulation(this, resumeStore = store) { SimulatedItem(2.hours) }
        simulation.player.play(Media("a", start = 1.hours + 55.minutes))
        simulation.pass(100.milliseconds)
        simulation.player.pause()
        simulation.settle()
        assertEquals(1.hours + 55.minutes, store.places["a"])
        simulation.player.seekTo(1.hours + 57.minutes)
        simulation.pass(1.seconds)
        simulation.player.stop()
        simulation.settle()
        assertEquals("save a null", store.calls.last())
        simulation.player.open(Media("a"))
        simulation.pass(1.seconds)
        assertEquals(Duration.ZERO, simulation.player.position())
    }

    /** The rows of `navigation.rs`, which has the same rules, and what happens where nobody goes on. */
    @Test
    fun aPlaceIsKeptOnlyWhereSomebodyGoesOn() {
        fun place(position: Duration, duration: Duration, isSound: Boolean = false) =
            placeToKeep(position, Duration.ZERO..duration, isSound)
        assertEquals(1.minutes, place(1.minutes, 90.minutes))
        assertEquals(1.minutes, place(1.minutes, 4.minutes))
        assertEquals(1.minutes, place(1.minutes, 1.hours, isSound = true))
        assertEquals(Duration.ZERO, place(1.minutes, 4.minutes, isSound = true))
        assertEquals(Duration.ZERO, place(1.minutes, 170.seconds))
        assertEquals(Duration.ZERO, place(5.seconds, 90.minutes))
        assertEquals(null, place(5300.seconds, 90.minutes))
        assertEquals(null, place(4.minutes - 15.seconds, 4.minutes))
        assertEquals(4.minutes - 16.seconds, place(4.minutes - 16.seconds, 4.minutes))
        // A short one has no credits, but it has an end.
        assertEquals(Duration.ZERO, place(169.seconds, 170.seconds))
        assertEquals(null, place(170.seconds, 170.seconds))
        // A clip is a film of its own.
        assertEquals(Duration.ZERO, placeToKeep(65.seconds, 1.minutes..10.minutes, isSound = false))
        assertEquals(null, placeToKeep(590.seconds, 1.minutes..10.minutes, isSound = false))
    }

    @Test
    fun aSongBeginsAtItsBeginning() = runTest {
        for ((item, place) in
            listOf(
                SimulatedItem(4.minutes, videoSize = null) to Duration.ZERO,
                // Nobody looks at this film, so nothing says how large its picture is.
                SimulatedItem(4.minutes, videoSize = null, tracks = Tracks(video = listOf(Track.Video("v")))) to 1.minutes,
            )) {
            val store = Store()
            val simulation = Simulation(this, resumeStore = store) { item }
            simulation.player.play(Media("a", start = 1.minutes))
            simulation.pass(100.milliseconds)
            simulation.player.pause()
            simulation.settle()
            assertEquals(place, store.places["a"])
        }
    }

    /** The app names a start for the first time only. */
    @Test
    fun whoeverLeavesDuringTheLastAdsHasSeenTheFilm() = runTest {
        val store = Store("a" to 5.minutes)
        var isAtItsEnd = false
        val wire = { engine: PlayerEngine ->
            object : Wire(engine) {
                override fun position(number: Int): Long =
                    if (isAtItsEnd) 10.minutes.inWholeNanoseconds else super.position(number)
            }
        }
        val simulation = Simulation(this, resumeStore = store, wire = wire)
        simulation.player.play(Media("a"))
        simulation.pass(1.seconds)
        isAtItsEnd = true
        simulation.engine.showAd(Ad("last", duration = 15.seconds))
        simulation.pass(5.seconds)
        assertEquals(Playing, simulation.state.status)
        simulation.player.stop()
        simulation.settle()
        // Otherwise the next time would begin with the last picture.
        assertEquals("save a null", store.calls.last())
    }

    @Test
    fun aMistakeOfTheEngineForgetsNoPlace() = runTest {
        val store = Store()
        var isGone = false
        val wire = { engine: PlayerEngine ->
            object : Wire(engine) {
                override fun position(number: Int): Long = if (isGone) Native.UNKNOWN else super.position(number)
            }
        }
        val simulation = Simulation(this, resumeStore = store, wire = wire)
        simulation.player.play(Media("a", start = 1.minutes))
        simulation.pass(25.seconds)
        val last = store.places.getValue("a")
        assertTrue(last > 1.minutes + 19.seconds, "$last")
        isGone = true
        simulation.engine.fail(XvpException.Internal("a mistake"))
        simulation.player.stop()
        simulation.settle()
        assertEquals(last, store.places["a"])
    }

    @Test
    fun theStartCountsOnce() = runTest {
        for (store in listOf(null, Store())) {
            val simulation = Simulation(this, resumeStore = store)
            simulation.player.setRepeat(Repeat.All)
            simulation.player.play(listOf(Media("a", start = 9.minutes), Media("b")))
            simulation.pass(1.minutes + 10.minutes + 100.milliseconds)
            assertEquals("a", simulation.state.media?.id)
            assertEquals(Duration.ZERO, simulation.player.position())
            simulation.pass(1.minutes)
            assertEquals(1.minutes, simulation.player.position())
        }
    }

    /** After a round, the store knows better than the app where the viewer is. */
    @Test
    fun theStoreStillCountsAfterTheEnd() = runTest {
        val simulation = playing(Store())
        simulation.player.setRepeat(Repeat.All)
        simulation.pass(20.minutes + 1.minutes)
        assertEquals("a", simulation.state.media?.id)
        assertTrue(simulation.player.position() > 1.minutes)
        val position = simulation.player.position()
        simulation.player.next()
        simulation.pass(1.seconds)
        simulation.player.previous()
        simulation.settle()
        assertEquals("a", simulation.state.media?.id)
        assertEquals(position, simulation.player.position())
    }

    @Test
    fun aLiveStreamHasNoPlace() = runTest {
        val store = Store()
        val simulation = Simulation(this, resumeStore = store) { SimulatedItem(duration = null) }
        simulation.player.play(Media("a"))
        simulation.pass(1.minutes)
        simulation.player.pause()
        simulation.pass(1.minutes)
        simulation.player.close()
        simulation.settle()
        assertEquals(listOf("load a"), store.calls)
    }

    @Test
    fun theSecondOfTheSameBeginsAtItsBeginning() = runTest {
        for (time in listOf(Duration.ZERO, 5.minutes)) {
            val simulation = Simulation(this, resumeStore = Store())
            simulation.player.play(listOf(Media("a"), Media("a")))
            simulation.pass(50.milliseconds) // it is not ready, so the next one is not prepared either
            simulation.pass(time)
            simulation.player.next()
            simulation.settle()
            assertEquals(Duration.ZERO, simulation.player.position())
        }
    }

    @Test
    fun theSecondOfTheSameStillBeginsThereAfterAFailure() = runTest {
        val simulation = Simulation(this, resumeStore = Store())
        simulation.player.play(listOf(Media("a"), Media("a")))
        simulation.pass(5.minutes)
        simulation.player.next()
        simulation.engine.fail(XvpException.Network())
        simulation.player.play()
        simulation.pass(100.milliseconds)
        assertEquals(Playing, simulation.state.status)
        assertEquals(Duration.ZERO, simulation.player.position())
    }

    // A store that is slow, or worse

    @Test
    fun aSlowStoreDoesNotHoldTheNextItemUp() = runTest {
        val store = Store("b" to 5.minutes)
        val simulation = playing(store)
        store.slowness = 2.seconds
        simulation.pass(9.minutes + 59.seconds)
        assertEquals("b", simulation.state.media?.id)
        assertEquals(5.minutes, simulation.player.position())
        simulation.pass(1.seconds)
        assertEquals(5.minutes + 1.seconds, simulation.player.position())
    }

    @Test
    fun nobodyWaitsForeverForAStore() = runTest {
        val store = Store("a" to 5.minutes).apply { slowness = 1.hours }
        val simulation = Simulation(this, resumeStore = store)
        simulation.player.play(Media("a"))
        simulation.pass(3.seconds - 1.milliseconds)
        assertEquals(Loading, simulation.state.status)
        simulation.pass(101.milliseconds)
        assertEquals(Playing, simulation.state.status)
        assertEquals(Duration.ZERO, simulation.player.position())
    }

    @Test
    fun aStoreThatFailsEndsNoFilm() = runTest {
        val lines = ArrayList<String>()
        withLogger({ _, message, _ -> lines += message }) {
            val store =
                object : ResumeStore {
                    override suspend fun load(mediaId: String): Duration? = throw IllegalStateException()

                    override suspend fun save(mediaId: String, position: Duration?, duration: Duration?) =
                        throw IllegalStateException()
                }
            val simulation = Simulation(this, resumeStore = store)
            simulation.player.play(Media("a"))
            simulation.pass(100.milliseconds + 1.seconds)
            assertEquals(1.seconds, simulation.player.position())
            simulation.player.pause()
            simulation.settle()
        }
        assertEquals(List(2) { "The ResumeStore failed" }, lines)
    }

    /** While it is slow, it only gets the last place of each item. */
    @Test
    fun aSlowStoreIsNotFloodedWithPlaces() = runTest {
        val store = Store()
        val simulation = playing(store)
        store.calls.clear()
        store.slowness = 1.minutes
        for (minute in 1..9) {
            simulation.player.seekTo(minute.minutes)
            simulation.pass(100.milliseconds)
        }
        simulation.player.pause()
        simulation.pass(5.minutes)
        assertEquals(listOf("save a 1m", "save a 9m"), store.calls)
        assertEquals(9.minutes, store.places["a"])
    }

    // Whoever is quicker than the store

    @Test
    fun whoeverComesBackAtOnceFindsTheirPlace() = runTest {
        val store = Store()
        val simulation = playing(store)
        store.slowness = 2.seconds
        simulation.pass(1.minutes)
        val position = simulation.player.position()
        simulation.player.stop()
        simulation.player.play(Media("a"))
        simulation.pass(100.milliseconds)
        assertEquals(position, simulation.player.position())
    }

    @Test
    fun aSeekDuringTheSearchCountsMore() = runTest {
        val store = Store("a" to 5.minutes).apply { slowness = 1.seconds }
        val simulation = Simulation(this, resumeStore = store)
        simulation.player.play(Media("a"))
        simulation.pass(500.milliseconds)
        simulation.player.seekTo(1.minutes)
        assertEquals(1.minutes, simulation.player.position())
        simulation.pass(100.milliseconds + 1.seconds)
        assertEquals(1.minutes + 1.seconds, simulation.player.position())
        assertEquals(1, simulation.wire.said.filterIsInstance<Wire.Open>().size)
        assertTrue(simulation.events.none { it is PlayerEvent.Finished })
    }

    @Test
    fun aStopDuringTheSearchCountsMore() = runTest {
        val store = Store().apply { slowness = 1.seconds }
        val simulation = Simulation(this, resumeStore = store)
        simulation.player.play(Media("a"))
        simulation.pass(500.milliseconds)
        simulation.player.stop()
        simulation.pass(1.minutes)
        assertEquals(PlaybackStatus.Idle, simulation.state.status)
        assertEquals(emptyList(), simulation.wire.said.filterIsInstance<Wire.Open>())
    }

    /** The search for the next item was still under way. */
    @Test
    fun whatIsGoneFromTheQueueIsNotPrepared() = runTest {
        val changes =
            listOf<XvpPlayer.() -> Unit>(
                { stop() },
                { updateQueue { it.items.take(1) } },
                { close() },
                {
                    skipTo(1)
                    updateQueue { it.items.take(1) }
                },
            )
        for (change in changes) {
            val store = Store().apply { slowness = 1.seconds }
            val simulation = Simulation(this, resumeStore = store)
            simulation.player.play(listOf(Media("a"), Media("b")))
            simulation.pass(1.seconds + 100.milliseconds + 500.milliseconds)
            assertEquals("load b", store.calls.last())
            simulation.player.change()
            simulation.pass(1.minutes)
            assertEquals(emptyList(), simulation.wire.said.filterIsInstance<Wire.Prepare>())
        }
    }

    @Test
    fun anItemThatChangesDuringTheSearchOpensAsItIsNow() = runTest {
        val store = Store("a" to 5.minutes).apply { slowness = 1.seconds }
        val simulation = Simulation(this, resumeStore = store)
        simulation.player.play(Media("a"))
        simulation.pass(500.milliseconds)
        simulation.player.play(Media("https://example.com/a", id = "a", clip = 1.minutes..2.minutes))
        simulation.pass(2.seconds)
        val (media, opening) = simulation.wire.said.filterIsInstance<Wire.Open>().single()
        assertEquals("https://example.com/a", media.uri)
        assertEquals(1.minutes, opening.start)
        assertEquals(2.minutes, opening.end)
    }

    // The end

    @Test
    fun theLastPlaceIsSavedBeforeItIsClosed() = runTest {
        val store = Store()
        val simulation = playing(store)
        simulation.pass(1.minutes)
        store.slowness = 5.seconds
        simulation.player.close()
        var isClosed = false
        val _ = launch {
            simulation.player.awaitClosed()
            isClosed = true
        }
        simulation.pass(4.seconds)
        assertFalse(isClosed)
        simulation.pass(1.seconds)
        assertTrue(isClosed)
        assertEquals(1.minutes + 1.seconds, store.places["a"])
    }

    private fun TestScope.playing(store: Store): Simulation {
        val simulation = Simulation(this, resumeStore = store)
        simulation.player.play(listOf(Media("a"), Media("b")))
        simulation.pass(100.milliseconds + 1.seconds)
        assertEquals(1.seconds, simulation.player.position())
        return simulation
    }
}
