package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest

@OptIn(InternalXvpApi::class)
class LookingInsideTest {

    @Test
    fun theReportSaysWhatHappened() = runTest {
        val simulation = Simulation(this)
        simulation.player.play(Media("a"))
        simulation.pass(100.milliseconds + 2.seconds)
        simulation.engine.recoverFrom(XvpException.Http(404, RequestPurpose.Subtitles))
        simulation.engine.fail(XvpException.Damaged("no end"))
        simulation.settle()
        val report = simulation.player.report()
        assertTrue(report.startsWith("Simulation\n"))
        for (word in listOf("Failed", "1920", "404", "no end", "played=2s", "2026-01-01T00:00:02.100Z")) {
            assertTrue(word in report, "$word is missing in\n$report")
        }
    }

    /** People post it in public. */
    @Test
    fun theReportGivesNothingAway() = runTest {
        val simulation = Simulation(this)
        val media =
            Media(
                "https://secret.example/film.m3u8?token=secret",
                title = "secret",
                headers = mapOf("Authorization" to "secret"),
                subtitles = listOf(SubtitleFile("https://secret.example/de.vtt", "de")),
            )
        simulation.player.play(media)
        simulation.pass(1.seconds)
        simulation.engine.fail(XvpException.Network(cause = java.io.IOException("secret.example is not there")))
        simulation.settle()
        assertFalse("secret" in simulation.player.report())
    }

    @Test
    fun onlyTheLastErrorsAreThere() = runTest {
        val simulation = Simulation(this)
        simulation.player.play(Media("a"))
        simulation.pass(1.seconds)
        repeat(12) { simulation.engine.recoverFrom(XvpException.Damaged("number $it.")) }
        val report = simulation.player.report()
        assertFalse("number 1." in report)
        assertTrue("number 2." in report && "number 11." in report)
    }

    @Test
    fun theReportNamesTheVersion() {
        assertTrue(Regex("""\d+\.\d+\.\d+.*""").matches(Xvp.version), Xvp.version)
    }

    @Test
    fun statisticsComeByThemselvesWhileSomethingChanges() = runTest {
        val simulation = Simulation(this)
        val seen = ArrayList<PlaybackStatistics>()
        val _ = backgroundScope.launch { simulation.player.statistics(every = 1.seconds).collect(seen::add) }
        simulation.settle()
        assertEquals(listOf(PlaybackStatistics()), seen)
        simulation.player.play(Media("a"))
        simulation.pass(5.seconds + 50.milliseconds)
        assertTrue(seen.size in 5..7, "$seen")
        assertEquals(seen.distinct(), seen)
        assertTrue(seen.last().played in 4.seconds..5.seconds, "$seen")
        // Nothing wakes up for nothing.
        simulation.player.pause()
        simulation.pass(3.seconds)
        val count = seen.size
        assertEquals(simulation.player.statistics(), seen.last())
        simulation.pass(100.seconds)
        assertEquals(count, seen.size)
        simulation.player.play()
        simulation.pass(3.seconds)
        assertTrue(seen.size in count + 2..count + 4)
    }

    @Test
    fun theStatisticsFollowTheItem() = runTest {
        val simulation = Simulation(this)
        assertEquals(PlaybackStatistics(), simulation.player.statistics())
        simulation.player.play(Media("a"))
        simulation.pass(100.milliseconds + 5.seconds)
        simulation.engine.stall()
        simulation.pass(15.seconds) // ten of them were there already
        simulation.engine.recover()
        simulation.pass(1.seconds)
        val statistics = simulation.player.statistics()
        assertEquals(100.milliseconds, statistics.startDelay)
        assertEquals(16.seconds, statistics.played)
        assertEquals(1, statistics.stallCount)
        assertEquals(5.seconds, statistics.stallTime)
        assertEquals(10.seconds, statistics.bufferedAhead)
        assertEquals("simulation", statistics.videoDecoder)
    }
}
