package com.xvpfoundation.xvp

import com.xvpfoundation.xvp.PlaybackStatus.Buffering
import com.xvpfoundation.xvp.PlaybackStatus.Ended
import com.xvpfoundation.xvp.PlaybackStatus.Failed
import com.xvpfoundation.xvp.PlaybackStatus.Idle
import com.xvpfoundation.xvp.PlaybackStatus.Loading
import com.xvpfoundation.xvp.PlaybackStatus.Paused
import com.xvpfoundation.xvp.PlaybackStatus.Playing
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
import kotlinx.coroutines.withTimeoutOrNull

/** What follows after what. Every item is a minute long, and takes 100 ms to load unless it was prepared. */
@OptIn(InternalXvpApi::class)
class QueueTest {

    // From one item to the next

    @Test
    fun theNextItemBeginsWithoutAGap() = runTest {
        val simulation = playing("a b c")
        simulation.forgetStates()
        simulation.pass(59.seconds - 1.milliseconds)
        simulation.assertAt("a", 1.minutes - 1.milliseconds)
        simulation.pass(1.milliseconds)
        simulation.assertAt("b", Duration.ZERO)
        simulation.pass(1.seconds)
        simulation.assertAt("b", 1.seconds)
        assertEquals(Playing, simulation.state.status)
        // It was loaded, so nobody saw a spinner.
        assertEquals(listOf(Playing), simulation.statuses())
        assertEquals(1, simulation.wire.said.filterIsInstance<Wire.Prepare>().count { it.media.id == "b" })
        // The engine has gone on with it, so nothing had to open.
        assertEquals(1, simulation.wire.said.filterIsInstance<Wire.Open>().size)
        assertEquals(1, simulation.wire.commands<Command.Follow>().size)
    }

    @Test
    fun thePlayerCatchesUpWithTheNextItem() = runTest {
        val (simulation, wire) = atTheBorder()
        wire.catchUp()
        simulation.pass(500.milliseconds)
        simulation.assertAt("b", 1.5.seconds)
        assertEquals(1, wire.said.filterIsInstance<Wire.Open>().size)
    }

    @Test
    fun whoGoesBackAtTheBorderSeesThat() = runTest {
        val (simulation, wire) = atTheBorder()
        simulation.player.seekTo(30.seconds)
        wire.catchUp()
        simulation.assertAt("a", 30.seconds)
        simulation.pass(100.milliseconds + 1.seconds)
        simulation.assertAt("a", 31.seconds)
        assertEquals(Playing, simulation.state.status)
        // It has opened once more, but nobody has seen it to its end.
        val reasons = simulation.events.filterIsInstance<PlayerEvent.Finished>().map { it.reason }
        assertEquals(listOf(FinishReason.Left), reasons)
    }

    @Test
    fun whoGoesOnAtTheBorderMissesNothing() = runTest {
        val (simulation, wire) = atTheBorder()
        simulation.forgetStates()
        simulation.player.next()
        wire.catchUp()
        simulation.pass(1.seconds)
        // It has played for a second before.
        simulation.assertAt("b", 2.seconds)
        assertEquals(listOf(Playing), simulation.statuses())
    }

    @Test
    fun whoPausesAtTheBorderIsAtTheNextItem() = runTest {
        val (simulation, wire) = atTheBorder()
        simulation.player.pause()
        wire.catchUp()
        assertEquals(Paused(), simulation.state.status)
        simulation.pass(1.seconds)
        // It has played for a second before.
        simulation.assertAt("b", 1.seconds)
    }

    @Test
    fun aQueueCanChangeAtTheBorder() = runTest {
        val (simulation, wire) = atTheBorder()
        simulation.player.updateQueue { queue -> queue.items.filter { it.id != "b" } }
        wire.catchUp()
        simulation.pass(100.milliseconds + 1.seconds)
        simulation.assertAt("c", 1.seconds)
        assertEquals("c", wire.said.filterIsInstance<Wire.Open>().last().media.id)
    }

    @Test
    fun aQueueCanEndAtTheBorder() = runTest {
        val (simulation, wire) = atTheBorder("a b")
        simulation.player.updateQueue { queue -> queue.items.take(1) }
        wire.catchUp()
        simulation.pass(1.seconds)
        assertEquals(Ended, simulation.state.status)
        assertEquals("a", simulation.state.media?.id)
        assertEquals(Command.Close, wire.commands<Command>().last())
    }

    @Test
    fun oneItemCanBeginToRepeatAtTheBorder() = runTest {
        val (simulation, wire) = atTheBorder()
        simulation.player.setRepeat(Repeat.One)
        wire.catchUp()
        simulation.pass(100.milliseconds + 1.seconds)
        simulation.assertAt("a", 1.seconds)
        assertEquals(Playing, simulation.state.status)
    }

    @Test
    fun theNextItemHasTenSecondsToLoadAtAnySpeed() = runTest {
        for (speed in 1..2) {
            val simulation =
                Simulation(this) { SimulatedItem(1.minutes, loadsIn = if (it.id == "b") 11.seconds else 100.milliseconds) }
            simulation.player.setSpeed(speed.toFloat())
            simulation.player.play(listOf(Media("a"), Media("b")))
            simulation.pass(100.milliseconds + 1.minutes / speed + 999.milliseconds)
            simulation.assertAt("b", Duration.ZERO)
            simulation.pass(501.milliseconds)
            simulation.assertAt("b", 500.milliseconds * speed)
        }
    }

    /** But who waits for long has to know why. */
    @Test
    fun aSlowItemShowsASpinner() = runTest {
        val simulation =
            Simulation(this) { SimulatedItem(1.minutes, loadsIn = if (it.id == "b") 20.seconds else 100.milliseconds) }
        simulation.player.play(listOf(Media("a"), Media("b")))
        simulation.pass(100.milliseconds + 1.minutes)
        simulation.assertAt("b", Duration.ZERO)
        simulation.pass(299.milliseconds)
        assertEquals(Playing, simulation.state.status)
        // The poster of the new item is there until its first picture.
        assertFalse(simulation.state.isReady)
        simulation.pass(1.milliseconds)
        assertEquals(Loading, simulation.state.status)
        simulation.pass(10.seconds)
        assertEquals(Playing, simulation.state.status)
        // Whoever goes there by hand has to see at once that it takes a while.
        simulation.player.skipTo(0)
        simulation.pass(1.seconds)
        simulation.player.next()
        assertEquals(Loading, simulation.state.status)
    }

    @Test
    fun aQueueEndsAfterItsLastItem() = runTest {
        val simulation = playing("a b")
        simulation.pass(2.minutes)
        assertEquals(Ended, simulation.state.status)
        simulation.assertAt("b", 1.minutes)
        // It ends only once.
        assertEquals(1, simulation.statuses().count { it == Ended })
        simulation.player.play()
        simulation.assertAt("a", Duration.ZERO)
        simulation.pass(100.milliseconds + 1.seconds)
        simulation.assertAt("a", 1.seconds)
    }

    @Test
    fun whoRepeatsAllGoesAround() = runTest {
        val simulation = playing("a b", Repeat.All)
        simulation.pass(2.minutes)
        simulation.assertAt("a", 1.seconds)
        simulation.pass(10.hours)
        simulation.assertAt("a", 1.seconds)
        assertTrue(Ended !in simulation.statuses())
    }

    @Test
    fun oneItemCanGoAroundAlone() = runTest {
        for (repeat in listOf(Repeat.All, Repeat.One)) {
            val simulation = playing("a", repeat)
            simulation.forgetStates()
            simulation.pass(59.seconds)
            simulation.assertAt("a", Duration.ZERO)
            simulation.pass(100.milliseconds + 1.seconds)
            simulation.assertAt("a", 1.seconds)
            assertTrue(Ended !in simulation.statuses())
            // Nothing has to open for that.
            assertEquals(1, simulation.wire.said.filterIsInstance<Wire.Open>().size)
        }
    }

    @Test
    fun whoRepeatsOneStaysInAQueue() = runTest {
        val simulation = playing("a b", Repeat.One)
        simulation.pass(5.minutes)
        assertEquals("a", simulation.state.media?.id)
        simulation.player.next()
        assertEquals("b", simulation.state.media?.id)
        simulation.pass(5.minutes)
        assertEquals("b", simulation.state.media?.id)
        // There is no item behind the last one.
        simulation.player.next()
        assertEquals("b", simulation.state.media?.id)
    }

    @Test
    fun repeatCanChangeAtTheLastMoment() = runTest {
        val simulation = playing("a b")
        simulation.pass(58.seconds)
        simulation.player.setRepeat(Repeat.One)
        simulation.pass(1.seconds)
        assertEquals("a", simulation.state.media?.id)
        simulation.pass(58.seconds)
        simulation.player.setRepeat(Repeat.Off)
        simulation.pass(3.seconds)
        assertEquals("b", simulation.state.media?.id)
    }

    // By hand

    @Test
    fun nextGoesOnAndStopsAtTheEnd() = runTest {
        val simulation = playing("a b")
        simulation.player.next()
        simulation.assertAt("b", Duration.ZERO)
        assertEquals(Loading, simulation.state.status)
        simulation.pass(1.seconds)
        simulation.player.next()
        simulation.assertAt("b", 900.milliseconds)
        simulation.player.setRepeat(Repeat.All)
        simulation.player.next()
        simulation.assertAt("a", Duration.ZERO)
    }

    @Test
    fun nextShowsNoSpinnerIfTheItemIsLoaded() = runTest {
        val simulation = playing("a b")
        simulation.pass(50.seconds)
        simulation.forgetStates()
        simulation.player.next()
        simulation.pass(1.seconds)
        simulation.assertAt("b", 1.seconds)
        assertEquals(listOf(Playing), simulation.statuses())
    }

    @Test
    fun previousGoesToTheStartAndThenToTheItemBefore() = runTest {
        val simulation = playing("a b")
        simulation.player.next()
        simulation.pass(100.milliseconds + 3.seconds)
        simulation.player.previous()
        simulation.assertAt("b", Duration.ZERO)
        simulation.pass(2.seconds)
        simulation.player.previous()
        simulation.assertAt("a", Duration.ZERO)
        simulation.pass(2.seconds)
        // In front of the first one there is nothing.
        simulation.player.previous()
        simulation.assertAt("a", Duration.ZERO)
        simulation.player.setRepeat(Repeat.All)
        simulation.player.previous()
        simulation.assertAt("b", Duration.ZERO)
    }

    @Test
    fun skippingToAnItemFindsTheNearestOne() = runTest {
        val simulation = playing("a b c")
        simulation.player.skipTo(2)
        simulation.assertAt("c", Duration.ZERO)
        simulation.pass(1.seconds)
        simulation.player.skipTo(9)
        simulation.assertAt("c", Duration.ZERO) // the current one starts over
        simulation.player.skipTo(-9)
        simulation.assertAt("a", Duration.ZERO)
    }

    @Test
    fun anEmptyQueueLeadsNowhere() = runTest {
        val simulation = Simulation(this)
        with(simulation.player) {
            next()
            previous()
            skipTo(3)
            seekTo(5.seconds)
            seekBy(5.seconds)
            stepForward()
            setShuffled(true)
            setRepeat(Repeat.All)
        }
        simulation.pass(1.seconds)
        assertEquals(Idle, simulation.state.status)
        assertTrue(simulation.events.isEmpty())
    }

    @Test
    fun quickCommandsCountOneByOne() = runTest {
        val simulation = playing("a b c d")
        simulation.player.next()
        simulation.player.next()
        simulation.player.next()
        simulation.player.previous()
        simulation.assertAt("c", Duration.ZERO)
        simulation.pass(100.milliseconds)
        simulation.assertAt("c", Duration.ZERO)
        assertEquals(Playing, simulation.state.status)
        simulation.pass(1.seconds)
        simulation.assertAt("c", 1.seconds)
    }

    @Test
    fun thePauseStaysFromItemToItem() = runTest {
        val simulation = playing("a b")
        simulation.player.pause()
        simulation.player.next()
        simulation.pass(1.minutes)
        simulation.assertAt("b", Duration.ZERO)
        assertEquals(Paused(), simulation.state.status)
        assertTrue(simulation.state.isReady)
    }

    /** An app that has just heard of the end may think that it is an item further than it is. */
    @Test
    fun aBorderIsNoEnd() = runTest {
        val simulation = playing("a b")
        simulation.player.pause()
        simulation.player.seekTo(1.minutes)
        simulation.pass(1.seconds)
        assertEquals(Paused(), simulation.state.status)
        simulation.assertAt("a", 1.minutes)
        simulation.player.play()
        simulation.pass(1.seconds)
        assertEquals("b", simulation.state.media?.id)
    }

    // Changes by the app

    @Test
    fun theNextItemCanChangeAfterItWasPrepared() = runTest {
        val simulation = playing("a b")
        simulation.pass(58.seconds)
        simulation.player.updateQueue { it.items.take(1) + Media("x") }
        simulation.pass(1.seconds)
        simulation.assertAt("x", Duration.ZERO)
        simulation.pass(1.seconds)
        assertEquals(Playing, simulation.state.status)
        assertEquals("a x", simulation.state.queue.items.joinToString(" ") { it.id })
    }

    @Test
    fun theNextItemCanGoAfterItWasPrepared() = runTest {
        val simulation = playing("a b")
        simulation.pass(58.seconds)
        simulation.player.updateQueue { it.items.take(1) }
        simulation.pass(1.seconds)
        assertEquals(Ended, simulation.state.status)
        simulation.assertAt("a", 1.minutes)
    }

    @Test
    fun theCurrentItemPlaysOnWhileTheQueueChanges() = runTest {
        val simulation = playing("a b c")
        simulation.player.skipTo(1)
        simulation.pass(100.milliseconds + 5.seconds)
        simulation.forgetStates()
        simulation.player.updateQueue { listOf(Media("x"), Media("y")) + it.items.drop(1) }
        simulation.assertAt("b", 5.seconds)
        assertEquals(2, simulation.state.queue.index)
        simulation.pass(1.seconds)
        simulation.assertAt("b", 6.seconds)
        assertEquals(listOf<PlaybackStatus>(Playing), simulation.statuses())
        assertEquals(2, simulation.wire.said.filterIsInstance<Wire.Open>().size)
    }

    @Test
    fun whoRemovesTheCurrentItemGetsTheNextOne() = runTest {
        val simulation = playing("a b c")
        simulation.player.updateQueue { queue -> queue.items.filter { it.id != "a" } }
        simulation.assertAt("b", Duration.ZERO)
        simulation.pass(100.milliseconds + 1.seconds)
        simulation.assertAt("b", 1.seconds)
        assertEquals("b c", simulation.state.queue.items.joinToString(" ") { it.id })
    }

    /** It was prepared with the address from before. */
    @Test
    fun theNextItemOpensWithItsNewAddress() = runTest {
        val simulation = playing("a b")
        val new = Media("https://example.com/new", id = "b")
        simulation.player.updateQueue { listOf(new) }
        simulation.pass(100.milliseconds + 1.seconds)
        simulation.assertAt("b", 1.seconds)
        assertEquals(new, simulation.wire.said.filterIsInstance<Wire.Open>().last().media)
    }

    @Test
    fun whoRemovesTheLastItemWhileItPlaysIsAtTheEnd() = runTest {
        val simulation = playing("a b")
        simulation.player.next()
        simulation.pass(1.seconds)
        simulation.player.updateQueue { it.items.take(1) }
        assertEquals(Ended, simulation.state.status)
        assertEquals("a", simulation.state.media?.id)
        simulation.pass(1.minutes)
        assertEquals(Ended, simulation.state.status)
        assertEquals(1, simulation.events.count { it.media.id == "a" && it is PlayerEvent.Finished })
        // Nothing will ever open there.
        assertEquals(false, withTimeoutOrNull(1.minutes) { simulation.player.awaitReady() })
        simulation.player.play()
        assertTrue(simulation.player.awaitReady())
        simulation.pass(1.seconds)
        simulation.assertAt("a", 1.seconds)
    }

    @Test
    fun whatIsAppendedAtTheEndPlaysAtOnce() = runTest {
        val simulation = playing("a")
        simulation.pass(1.minutes)
        assertEquals(Ended, simulation.state.status)
        simulation.player.updateQueue { it.items + Media("b") }
        simulation.assertAt("b", Duration.ZERO)
        simulation.pass(100.milliseconds + 1.seconds)
        simulation.assertAt("b", 1.seconds)
    }

    @Test
    fun whatIsAppendedWaitsIfNobodyWantsToPlay() = runTest {
        val simulation = playing("a")
        simulation.pass(1.minutes)
        simulation.player.pause()
        simulation.player.updateQueue { it.items + Media("b") }
        simulation.pass(1.minutes)
        assertEquals("a", simulation.state.media?.id)
        assertEquals(Paused(), simulation.state.status)
        simulation.player.play()
        assertEquals("b", simulation.state.media?.id)
    }

    @Test
    fun anEmptyPlayerOpensTheFirstItem() = runTest {
        val simulation = Simulation(this)
        simulation.player.updateQueue { listOf(Media("a"), Media("b")) }
        simulation.pass(1.seconds)
        simulation.assertAt("a", Duration.ZERO)
        assertEquals(Paused(), simulation.state.status)
    }

    @Test
    fun anEmptyListIsTheSameAsStop() = runTest {
        val simulation = playing("a b")
        simulation.player.updateQueue { emptyList() }
        assertEquals(Idle, simulation.state.status)
        simulation.player.play(listOf(Media("a")))
        simulation.player.play(emptyList())
        assertEquals(PlayerState(), simulation.state)
        simulation.player.open(Media("a"))
        assertEquals(Paused(), simulation.state.status)
    }

    /** Another command comes between the question and the answer. */
    @Test
    fun aChangeSeesTheLastQueue() = runTest {
        val simulation = playing("a b")
        var calls = 0
        simulation.player.updateQueue {
            if (calls++ == 0) simulation.player.next()
            it.items + Media("after-${it.index}")
        }
        assertEquals(2, calls)
        assertEquals("a b after-1", simulation.state.queue.items.joinToString(" ") { it.id })
        assertEquals("b", simulation.state.media?.id)
    }

    // The same item again

    @Test
    fun theSameItemGoesOn() = runTest {
        val simulation = playing("a b")
        simulation.player.play(listOf(Media("a", title = "New"), Media("b")))
        simulation.pass(1.seconds)
        simulation.assertAt("a", 2.seconds)
        assertEquals("New", simulation.state.metadata.title)
        simulation.player.open(Media("https://example.com/a?token=2", id = "a"))
        simulation.pass(1.seconds)
        simulation.assertAt("a", 3.seconds)
        assertEquals(1, simulation.wire.said.filterIsInstance<Wire.Open>().size)
        assertEquals("https://example.com/a?token=2", simulation.wire.said.filterIsInstance<Wire.Update>().last().media.uri)
        assertTrue(simulation.events.none { it is PlayerEvent.Finished })
    }

    @Test
    fun anotherPartOfTheSameItemOpensAtTheSamePlace() = runTest {
        val simulation = playing("a")
        simulation.pass(9.seconds)
        simulation.player.open(Media("a", clip = 5.seconds..20.seconds))
        simulation.assertAt("a", 10.seconds)
        simulation.pass(100.milliseconds + 1.seconds)
        simulation.assertAt("a", 11.seconds)
        assertEquals(5.seconds..20.seconds, simulation.player.progress().range)
        simulation.pass(9.seconds)
        assertEquals(Ended, simulation.state.status)
        simulation.assertAt("a", 20.seconds)
        simulation.player.play()
        simulation.assertAt("a", 5.seconds)
    }

    @Test
    fun twoOfTheSamePlayOneAfterTheOther() = runTest {
        val simulation = playing("a a b")
        assertEquals(0, simulation.state.queue.index)
        simulation.pass(59.seconds)
        assertEquals(1, simulation.state.queue.index)
        simulation.assertAt("a", Duration.ZERO)
        simulation.pass(1.minutes)
        simulation.assertAt("b", Duration.ZERO)
        val finished = simulation.events.filterIsInstance<PlayerEvent.Finished>()
        assertEquals(listOf("a", "a"), finished.map { it.media.id })
        assertTrue(finished.all { it.reason == FinishReason.Ended })
    }

    // Failures

    @Test
    fun aFailureStaysAndTheViewerCanGoOn() = runTest {
        val error = XvpException.Damaged("no end")
        val simulation = playing("a bad c", error = error)
        simulation.player.next()
        simulation.pass(1.seconds)
        assertEquals(Failed(error), simulation.state.status)
        assertEquals("bad", simulation.state.media?.id)
        simulation.pass(1.hours)
        assertEquals("bad", simulation.state.media?.id)
        simulation.player.next()
        simulation.pass(100.milliseconds + 1.seconds)
        simulation.assertAt("c", 1.seconds)
        assertEquals(Playing, simulation.state.status)
    }

    /** It was prepared, and failed while nobody could see it. */
    /** Something can go wrong behind the end, such as a decoder. Nobody looks at that any more. */
    @Test
    fun whatIsOverCannotFail() = runTest {
        for (goBack in listOf<XvpPlayer.() -> Unit>({ play() }, { seekTo(0.seconds) }, { play(Media("a")) })) {
            val simulation = playing("a")
            simulation.pass(10.minutes)
            assertEquals(PlaybackStatus.Ended, simulation.state.status)
            simulation.engine.fail(XvpException.Damaged("late"))
            simulation.settle()
            assertEquals(PlaybackStatus.Ended, simulation.state.status)
            assertTrue("late" in simulation.player.report())
            simulation.player.open(Media("a"))
            simulation.player.updateQueue { it.items }
            simulation.settle()
            assertEquals(PlaybackStatus.Ended, simulation.state.status)
            // The engine is broken, so the item opens anew.
            simulation.player.goBack()
            simulation.pass(100.milliseconds + 1.seconds)
            assertEquals(PlaybackStatus.Playing, simulation.state.status)
            assertEquals(1.seconds, simulation.player.position())
        }
    }

    @Test
    fun aFailureOfTheNextItemShowsOnceItIsThere() = runTest {
        val error = XvpException.Damaged("no end")
        val simulation = playing("a bad c", error = error)
        simulation.pass(58.seconds)
        assertEquals(Playing, simulation.state.status)
        assertTrue(simulation.events.none { it is PlayerEvent.Finished })
        simulation.pass(1.seconds + 100.milliseconds)
        assertEquals(Failed(error), simulation.state.status)
        assertEquals("bad", simulation.state.media?.id)
    }

    @Test
    fun aPlayerCanSkipWhatFails() = runTest {
        val simulation =
            playing("a bad bad c", error = XvpException.Damaged("no end"), skips = true)
        simulation.pass(1.minutes + 200.milliseconds)
        simulation.pass(100.milliseconds)
        assertEquals("c", simulation.state.media?.id)
        assertEquals(Playing, simulation.state.status)
        val finished = simulation.events.filterIsInstance<PlayerEvent.Finished>().map { it.media.id to it.reason }
        assertEquals(
            listOf("a" to FinishReason.Ended, "bad" to FinishReason.Failed, "bad" to FinishReason.Failed),
            finished,
        )
    }

    @Test
    fun aQueueOfFailuresEndsAfterOneRound() = runTest {
        val error = XvpException.Damaged("no end")
        for (repeat in Repeat.entries) {
            val simulation = Simulation(this, PlaybackPreferences(skipsFailedItems = true)) { SimulatedItem(error = error) }
            simulation.player.setRepeat(repeat)
            simulation.player.play(List(3) { Media("bad-$it") })
            simulation.pass(1.hours)
            assertIs<Failed>(simulation.state.status)
            assertEquals(if (repeat == Repeat.One) 1 else 3, simulation.events.size)
        }
    }

    @Test
    fun aLostConnectionSkipsNothing() = runTest {
        val simulation = playing("a b", skips = true)
        simulation.engine.fail(XvpException.Network())
        simulation.pass(1.minutes)
        assertEquals("a", simulation.state.media?.id)
        assertIs<Failed>(simulation.state.status)
    }

    @Test
    fun whoeverWaitsSeesTheFailure() = runTest {
        val simulation = playing("a b", skips = true)
        simulation.player.pause()
        simulation.engine.fail(XvpException.Damaged("no end"))
        simulation.pass(1.minutes)
        assertEquals("a", simulation.state.media?.id)
        assertIs<Failed>(simulation.state.status)
    }

    // Mixing

    @Test
    fun aMixedQueuePlaysInItsOrder() = runTest {
        val simulation = playing("a b c d e")
        simulation.player.setShuffled(true)
        val names = simulation.state.queue.items.map { it.id }
        assertEquals("a", names.first())
        assertEquals("abcde".toSet(), names.joinToString("").toSet())
        for (name in names) {
            assertEquals(name, simulation.state.media?.id)
            simulation.pass(1.minutes)
        }
        assertEquals(Ended, simulation.state.status)
        simulation.player.setShuffled(false)
        assertEquals("a b c d e", simulation.state.queue.items.joinToString(" ") { it.id })
        assertFalse(simulation.state.queue.isShuffled)
    }

    /** Two screens compare lists all the time. */
    @Test
    fun theSameListComesBackWhileItPlays() = runTest {
        val simulation = playing("a b c")
        val items = simulation.state.queue.items
        simulation.player.setVolume(0.5f)
        simulation.pass(1.minutes)
        assertEquals("b", simulation.state.media?.id)
        assertSame(items, simulation.state.queue.items)
    }

    @Test
    fun aStallAtTheBorderIsNoFailure() = runTest {
        val simulation = playing("a b")
        simulation.pass(40.seconds)
        simulation.engine.stall()
        simulation.pass(30.seconds)
        assertEquals("a", simulation.state.media?.id)
        assertEquals(Buffering, simulation.state.status)
        simulation.engine.recover()
        simulation.pass(10.seconds)
        assertEquals("b", simulation.state.media?.id)
        assertEquals(Playing, simulation.state.status)
    }

    /** The engine plays "b" already, but the player has yet to hear of it. */
    private fun TestScope.atTheBorder(names: String = "a b c"): Pair<Simulation, SlowWire> {
        val simulation = playing(names, wire = ::SlowWire)
        val wire = simulation.wire as SlowWire
        simulation.pass(58.seconds)
        wire.isSlow = true
        simulation.pass(2.seconds)
        simulation.assertAt("a", 1.minutes)
        return simulation to wire
    }

    private fun TestScope.playing(
        names: String,
        repeat: Repeat = Repeat.Off,
        error: XvpException? = null,
        skips: Boolean = false,
        wire: (PlayerEngine) -> Wire = ::Wire,
    ): Simulation {
        val simulation =
            Simulation(this, PlaybackPreferences(skipsFailedItems = skips), wire = wire) { media ->
                SimulatedItem(duration = 1.minutes, error = error.takeIf { media.id == "bad" })
            }
        simulation.player.setRepeat(repeat)
        simulation.player.play(names.split(' ').map { Media(it) })
        simulation.pass(100.milliseconds + 1.seconds)
        simulation.assertAt(names.substringBefore(' '), 1.seconds)
        return simulation
    }

    private fun Simulation.assertAt(id: String, position: Duration) {
        assertEquals(id, state.media?.id)
        assertEquals(position, player.position())
    }

    /** What the engine says can take a while. */
    private class SlowWire(engine: PlayerEngine) : Wire(engine) {
        private val news = ArrayList<News>()
        private var listener: Listener? = null
        var isSlow = false

        override fun start(listener: Listener) {
            this.listener = listener
            super.start(
                object : Listener by listener {
                    override fun onNews(news: News) {
                        if (isSlow) this@SlowWire.news += news else listener.onNews(news)
                    }
                }
            )
        }

        fun catchUp() {
            isSlow = false
            news.forEach { listener?.onNews(it) }
            news.clear()
        }
    }
}
