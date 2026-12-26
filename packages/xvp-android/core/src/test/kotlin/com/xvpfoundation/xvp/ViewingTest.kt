package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TestTimeSource

class ViewingTest {

    private val time = TestTimeSource()
    private val item = OpenItem(Entry(Media("a")), time.markNow())
    private val viewing = Viewing(time.markNow())

    @Test
    fun theDelayCountsFromTheWish() {
        time += 5.seconds
        viewing.wish(time.markNow())
        time += 1.seconds
        assertNull(statistics().startDelay)
        assertEquals(1.seconds, viewing.start(time.markNow()))
        assertEquals(1.seconds, statistics().startDelay)
        // A pause and another wish are no second start.
        viewing.wish(time.markNow())
        assertEquals(1.seconds, statistics().startDelay)
    }

    /** The engine says how long ago it was, and the picture can be older than the wish. */
    @Test
    fun nobodyHasWaitedForAPictureThatWasThere() {
        time += 5.seconds
        val before = time.markNow()
        time += 1.seconds
        viewing.wish(time.markNow())
        assertEquals(Duration.ZERO, viewing.start(before))
    }

    @Test
    fun eachTryToConnectCountsOnce() {
        hear(News.Status.Phase.Reconnecting, attempt = 1)
        hear(News.Status.Phase.Reconnecting, attempt = 1) // for another command
        hear(News.Status.Phase.Reconnecting, attempt = 2)
        hear(News.Status.Phase.Playing)
        hear(News.Status.Phase.Reconnecting, attempt = 1)
        assertEquals(3, statistics().reconnectCount)
    }

    @Test
    fun theEngineKnowsTheRest() {
        val counted = PlaybackStatistics(played = 4.seconds, stallCount = 2, receivedBytes = 9, bandwidth = 7)
        val statistics = viewing.statistics(counted, item)
        assertEquals(4.seconds, statistics.played)
        assertEquals(2, statistics.stallCount)
        assertEquals(9, statistics.receivedBytes)
        assertEquals(7, statistics.bandwidth)
    }

    @Test
    fun whoSeesItOnceMoreCountsAnew() {
        val before =
            PlaybackStatistics(null, played = 9.seconds, 2, stallTime = 3.seconds, receivedBytes = 9, shownPictures = 100)
        val again = Viewing(time.markNow(), before)
        val now =
            PlaybackStatistics(null, played = 11.seconds, 3, stallTime = 4.seconds, receivedBytes = 10, shownPictures = 130)
        val statistics = again.statistics(now, item)
        assertEquals(2.seconds, statistics.played)
        assertEquals(1, statistics.stallCount)
        assertEquals(1.seconds, statistics.stallTime)
        assertEquals(1, statistics.receivedBytes)
        assertEquals(30, statistics.shownPictures)
        // An engine that has just gone has counted nothing, and nothing is less than that.
        assertEquals(PlaybackStatistics(), again.statistics(PlaybackStatistics(), item))
    }

    @Test
    fun whatIsOverStaysAsItWas() {
        viewing.end(PlaybackStatistics(played = 10.seconds))
        assertTrue(viewing.isOver)
        assertEquals(10.seconds, statistics().played)
    }

    private fun hear(phase: News.Status.Phase, attempt: Int = 0) =
        viewing.hear(News.Status(1, 1, phase, attempt))

    private fun statistics() = viewing.statistics(PlaybackStatistics(), item)
}
