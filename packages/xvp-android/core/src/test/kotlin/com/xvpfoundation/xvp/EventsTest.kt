package com.xvpfoundation.xvp

import com.xvpfoundation.xvp.PlayerEvent.AdFinished
import com.xvpfoundation.xvp.PlayerEvent.AdStarted
import com.xvpfoundation.xvp.PlayerEvent.Finished
import com.xvpfoundation.xvp.PlayerEvent.Recovered
import com.xvpfoundation.xvp.PlayerEvent.Started
import com.xvpfoundation.xvp.PlayerEvent.TimedMetadata
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest

@OptIn(InternalXvpApi::class)
class EventsTest {

    @Test
    fun eachItemStartsAndFinishesOnce() = runTest {
        val simulation = playing("a", "b")
        simulation.pass(10.minutes)
        val (first, second, third, fourth) = simulation.events
        assertEquals(Started(Media("a"), 100.milliseconds), first)
        assertIs<Finished>(second)
        assertEquals(Media("a"), second.media)
        assertEquals(FinishReason.Ended, second.reason)
        assertNull(second.error)
        assertEquals(1.minutes, second.statistics.played)
        // It was prepared, so nobody has waited.
        assertEquals(Started(Media("b"), Duration.ZERO), third)
        assertIs<Finished>(fourth)
        assertEquals(4, simulation.events.size)
    }

    @Test
    fun whoeverGoesAwayHasLeft() = runTest {
        val simulation = playing("a", "b")
        simulation.player.next()
        simulation.settle()
        val finished = assertIs<Finished>(simulation.events.last())
        assertEquals("a", finished.media.id)
        assertEquals(FinishReason.Left, finished.reason)
        assertEquals(1.seconds, finished.statistics.played)
        simulation.pass(1.seconds)
        simulation.player.stop()
        simulation.settle()
        assertEquals(listOf("a", "a", "b", "b"), simulation.events.map { it.media.id })
        assertEquals(FinishReason.Left, (simulation.events.last() as Finished).reason)
    }

    /** The engine still counts for the item before. */
    @Test
    fun whoeverGoesOnAtOnceHasSeenNothing() = runTest {
        val simulation = playing("a", "b")
        simulation.engine.stall()
        simulation.pass(20.seconds)
        assertEquals(1, simulation.player.statistics().stallCount)
        simulation.player.next()
        assertEquals(PlaybackStatistics(), simulation.player.statistics())
        simulation.player.stop()
        simulation.settle()
        val (first, second) = simulation.events.filterIsInstance<Finished>()
        assertEquals(1, first.statistics.stallCount)
        assertEquals(PlaybackStatistics(), second.statistics)
    }

    @Test
    fun aFailureSaysWhy() = runTest {
        val simulation = playing("a")
        val error = XvpException.Damaged("no end")
        simulation.engine.fail(error)
        simulation.settle()
        val finished = assertIs<Finished>(simulation.events.last())
        assertSame(error, finished.error)
        assertEquals(FinishReason.Failed, finished.reason)
        // Nothing follows, wherever the viewer goes.
        simulation.player.close()
        simulation.settle()
        assertSame(finished, simulation.events.last())
    }

    @Test
    fun theLastEventComesWhenItCloses() = runTest {
        val simulation = playing("a")
        simulation.player.close()
        simulation.settle()
        val finished = assertIs<Finished>(simulation.events.last())
        assertEquals(FinishReason.Left, finished.reason)
        assertEquals(1.seconds, finished.statistics.played)
        assertEquals("simulation", finished.statistics.videoDecoder)
    }

    /** Statistics of a series want to know how often somebody has seen it. */
    @Test
    fun eachRoundIsAViewingOfItsOwn() = runTest {
        val simulation = playing("a")
        simulation.player.setRepeat(Repeat.One)
        simulation.pass(2.minutes + 1.seconds)
        assertEquals(
            listOf("Started", "Finished", "Started", "Finished", "Started"),
            simulation.events.map { it::class.simpleName },
        )
        val (first, second) = simulation.events.filterIsInstance<Finished>()
        assertEquals(1.minutes, first.statistics.played)
        assertEquals(1.minutes, second.statistics.played)
        assertEquals(100.milliseconds, second.statistics.startDelay)
    }

    @Test
    fun theDelayCountsFromTheWishToPlay() = runTest {
        val simulation = Simulation(this) { SimulatedItem(loadsIn = 1.seconds) }
        simulation.player.open(Media("a"))
        simulation.pass(400.milliseconds)
        simulation.player.play()
        simulation.pass(1.seconds)
        assertEquals(Started(Media("a"), 600.milliseconds), simulation.events.single())
        assertEquals(600.milliseconds, simulation.player.statistics().startDelay)
    }

    // What an app sees when it hears something

    @Test
    fun theStateIsAsNewAsTheEvent() = runTest {
        val seen = ArrayList<String>()
        val simulation =
            Simulation(this, onEvent = { seen += "${it::class.simpleName} ${state.status}" }) {
                SimulatedItem(duration = 1.minutes)
            }
        simulation.player.play(Media("a"))
        simulation.pass(2.minutes)
        assertEquals(listOf("Started Playing", "Finished Ended"), seen)
    }

    @Test
    fun anAppMayCallThePlayerFromInside() = runTest {
        val simulation =
            Simulation(this, onEvent = { if (it is Finished) player.updateQueue { queue -> queue.items + Media("b") } }) {
                SimulatedItem(duration = 1.minutes)
            }
        simulation.player.play(Media("a"))
        simulation.pass(1.minutes + 200.milliseconds)
        assertEquals("b", simulation.state.media?.id)
        assertEquals(PlaybackStatus.Playing, simulation.state.status)
    }

    /** What an app does wrong in its statistics must not end its film. */
    @Test
    fun whatAnAppThrowsGoesToTheLog() = runTest {
        val lines = ArrayList<String>()
        withLogger({ level, message, cause -> lines += "$level $message ${cause?.message}" }) {
            val simulation = Simulation(this, onEvent = { throw IllegalStateException("oops") }) { SimulatedItem(1.minutes) }
            simulation.player.play(listOf(Media("a"), Media("b")))
            simulation.pass(3.minutes)
            assertEquals(PlaybackStatus.Ended, simulation.state.status)
            assertEquals(4, simulation.events.size)
        }
        assertEquals(List(4) { "Error onEvent has failed oops" }, lines)
    }

    // What else happens

    @Test
    fun adsStartAndFinish() = runTest {
        val simulation = playing("a")
        val first = Ad("break", index = 0, count = 2, duration = 15.seconds)
        val second = Ad("break", index = 1, count = 2, duration = 15.seconds, canSkip = true)
        simulation.events.clear()
        simulation.engine.showAd(first)
        assertEquals(first, simulation.state.ad)
        simulation.player.skipAd() // not yet
        simulation.engine.showAd(second)
        simulation.pass(5.seconds)
        assertEquals(5.seconds, simulation.player.progress().adPosition)
        simulation.player.skipAd()
        simulation.settle()
        assertNull(simulation.state.ad)
        assertNull(simulation.player.progress().adPosition)
        val media = Media("a")
        val expected =
            listOf(
                AdStarted(media, first),
                AdFinished(media, first, wasSkipped = false),
                AdStarted(media, second),
                AdFinished(media, second, wasSkipped = true),
            )
        assertEquals<List<PlayerEvent>>(expected, simulation.events)
    }

    @Test
    fun anAdEndsWithItsItem() = runTest {
        val simulation = playing("a")
        val ad = Ad("break", duration = 15.seconds)
        simulation.engine.showAd(ad)
        simulation.player.close()
        simulation.settle()
        val (before, last) = simulation.events.takeLast(2)
        assertEquals(AdFinished(Media("a"), ad), before)
        assertIs<Finished>(last)
    }

    @Test
    fun aRecoveryIsToldAtOnce() = runTest {
        val simulation = playing("a")
        val error = XvpException.Http(404, RequestPurpose.Subtitles)
        simulation.engine.recoverFrom(error)
        simulation.settle()
        assertEquals(Recovered(Media("a"), error), simulation.events.last())
        assertEquals(PlaybackStatus.Playing, simulation.state.status)
        assertTrue("404" in simulation.player.report())
    }

    @Test
    fun dataWithADateIsAnEvent() = runTest {
        val simulation = playing("a")
        val range = News.Range(1, 5.seconds, "ad-1", null, 0.seconds, null, """ID="ad-1",SCTE35-OUT=0xFC30""")
        simulation.player.core.onNews(range)
        simulation.settle()
        val event = assertIs<TimedMetadata>(simulation.events.last())
        assertEquals("urn:scte:scte35:2013:bin", event.scheme)
        assertEquals(Media("a"), event.media)
    }

    @Test
    fun whatAManifestAnnouncesIsAnEvent() = runTest {
        val simulation = playing("a")
        val message = News.Message(1, 5.seconds, null, "urn:a", "1", id = 0xFFFFFFFF, byteArrayOf(1), title = null)
        simulation.player.core.onNews(message)
        simulation.settle()
        val expected =
            TimedMetadata(
                Media("a"),
                "urn:a",
                id = "4294967295",
                start = 5.seconds,
                values = mapOf("value" to "1"),
                data = byteArrayOf(1),
            )
        assertEquals(expected, simulation.events.last())
    }

    @Test
    fun whatTheNextItemAnnouncesWaitsForItsTurn() = runTest {
        val simulation = playing("a", "b")
        // The next item is ready by now.
        simulation.pass(50.seconds)
        val news =
            listOf(
                News.Range(2, 5.seconds, "ad-1", null, 0.seconds, null, """ID="ad-1""""),
                News.Message(2, 5.seconds, null, "urn:a", "1", id = 1, byteArrayOf(1), title = null),
                News.About(2, mapOf("title" to "Song 1", "StreamTitle" to "Song 1"), emptyList()),
            )
        news.forEach(simulation.player.core::onNews)
        simulation.settle()
        assertEquals(emptyList(), simulation.events.filterIsInstance<TimedMetadata>())
        simulation.pass(10.seconds)
        assertEquals("b", simulation.state.media?.id)
        val told = simulation.events.filterIsInstance<TimedMetadata>()
        assertEquals(List(3) { Media("b") }, told.map { it.media })
    }

    @Test
    fun whatTheServiceSaysOfTheStreamIsInTheMetadata() = runTest {
        val data = listOf(SessionData("com.example.title", "de", "Nacht"))
        val simulation = Simulation(this) { SimulatedItem(metadata = Metadata(sessionData = data)) }
        simulation.player.play(Media("a"))
        simulation.pass(1.seconds)
        assertEquals(data, simulation.state.metadata.sessionData)
    }

    @Test
    fun theSongOfAStationIsAnEventOnce() = runTest {
        val simulation = playing("a")
        val before = simulation.events.size
        for (song in listOf("Song 1", "Song 1", "Song 2")) {
            simulation.player.core.onNews(News.About(1, mapOf("title" to song, "StreamTitle" to song), emptyList()))
            simulation.settle()
        }
        simulation.player.core.onNews(News.About(1, mapOf("title" to "The film"), emptyList()))
        simulation.settle()
        val songs = simulation.events.drop(before).map { assertIs<TimedMetadata>(it) }
        assertEquals(listOf("Song 1", "Song 2"), songs.map { it.values["StreamTitle"] })
        assertEquals(setOf("icy"), songs.map { it.scheme }.toSet())
    }

    @Test
    fun theLogIsBackAfterATestThatFails() {
        val before = Xvp.logger
        assertFailsWith<IllegalStateException> { withLogger({ _, _, _ -> }) { error("failed") } }
        assertSame(before, Xvp.logger)
    }

    private fun TestScope.playing(vararg names: String): Simulation {
        val simulation = Simulation(this) { SimulatedItem(duration = 1.minutes) }
        simulation.player.play(names.map { Media(it) })
        simulation.pass(100.milliseconds + 1.seconds)
        return simulation
    }
}

/** Hears the log while [block] runs. The tests that come after it have the log that was there before. */
internal inline fun withLogger(logger: XvpLogger, block: () -> Unit) {
    val before = Xvp.logger
    Xvp.setLogger(logger)
    try {
        block()
    } finally {
        Xvp.setLogger(before)
    }
}
