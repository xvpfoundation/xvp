package com.xvpfoundation.xvp

import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.measureTime
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import mockwebserver3.MockResponse
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** The numbers of [PlaybackStatistics] next to what has really happened. */
@RunWith(AndroidJUnit4::class)
class StatisticsTest {

    private val stage = StageRule()

    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(stage)

    private val server = MediaServer()
    private val events = CopyOnWriteArrayList<PlayerEvent>()
    private val player = XvpPlayer(InstrumentationRegistry.getInstrumentation().targetContext, onEvent = events::add)

    /** While this is so, nothing arrives that plays after four seconds. */
    @Volatile private var isSilent = false

    @AfterTest
    fun close(): Unit = runBlocking {
        isSilent = false
        player.close()
        player.awaitClosed()
        server.close()
    }

    private suspend fun await(what: String, isSo: PlayerState.() -> Boolean) {
        val state = withTimeoutOrNull(15.seconds) { player.state.first { it.isSo() } }
        checkNotNull(state) { "Not $what, but at ${player.position()}: ${player.state.value}" }
    }

    /** How long something took, and how much of that counts as played. */
    private suspend fun during(what: String, act: suspend () -> Unit): Pair<Duration, Duration> {
        val before = player.statistics().played
        val time = measureTime { act() }
        val played = player.statistics().played - before
        Log.i("XVPTest", "$what took $time, and $played of that is played")
        return time to played
    }

    @Test
    fun onlyWhatSomebodySeesIsPlayed(): Unit = runBlocking {
        val _ = stage.show(player)
        player.play(Media("file:///android_asset/stream/master.m3u8"))
        await("playing") { isPlaying && isReady }
        delay(500.milliseconds) // a sound device takes a moment
        for (speed in listOf(1f, 2f, 0.5f)) {
            player.setSpeed(speed)
            delay(300.milliseconds)
            val (time, played) = during("Speed $speed") { delay(1.5.seconds) }
            // The sound corrects the position, and at half the speed that is twice the time.
            val most = 300.milliseconds / minOf(speed, 1f).toDouble()
            assertTrue((time - played).absoluteValue < most, "$played of $time at speed $speed")
        }
        player.setSpeed(1f)
        player.pause()
        await("a pause") { status is PlaybackStatus.Paused }
        delay(300.milliseconds)
        val (_, paused) = during("A pause") { delay(1.seconds) }
        assertEquals(Duration.ZERO, paused)
        player.seekTo(1.seconds)
        player.play()
        await("playing") { isPlaying && !isSeeking }
        stage.leave()
        await("the way home") { !isPlaying }
        delay(300.milliseconds)
        val (_, away) = during("Another app") { delay(1.seconds) }
        assertEquals(Duration.ZERO, away)
        stage.comeBack()
        await("back again") { isPlaying }
        assertEquals(0 to Duration.ZERO, player.statistics().run { stallCount to stallTime })
    }

    @Test
    fun aSilentServerIsAStallAndAMissingOneAFailure(): Unit = runBlocking {
        val _ = stage.show(player)
        server.trouble = { request ->
            while (isSilent && request.isForLater) Thread.sleep(10)
            null
        }
        isSilent = true
        player.play(Media(server.at("stream/master.m3u8"), start = 2.seconds))
        await("waiting") { isReady && status == PlaybackStatus.Buffering }
        delay(2.seconds)
        isSilent = false
        await("playing") { isPlaying }
        delay(500.milliseconds)
        val stalled = player.statistics()
        Log.i("XVPTest", "After a stall: $stalled")
        assertEquals(1, stalled.stallCount)
        assertTrue(stalled.stallTime in 1.9.seconds..4.seconds, "$stalled")
        assertEquals(0, stalled.reconnectCount)

        // One that asks for what follows only later, or the answer would end the film before it begins.
        server.trouble = { request ->
            if (request.isForLater) Thread.sleep(1000)
            if (request.isForLater) MockResponse(code = 404) else null
        }
        player.play(Media(server.at("stream/master.m3u8"), id = "broken", start = 2.seconds))
        val time = measureTime { await("a failure") { media?.id == "broken" && error != null } }
        // The state is there first, and the event a moment later.
        fun lastEnd() = events.filterIsInstance<PlayerEvent.Finished>().lastOrNull { it.media.id == "broken" }
        withTimeout(2.seconds) { while (lastEnd() == null) delay(5.milliseconds) }
        val end = checkNotNull(lastEnd())
        Log.i("XVPTest", "Failed after $time: ${end.statistics}")
        assertEquals(FinishReason.Failed, end.reason)
        assertTrue(end.statistics.played in 1.4.seconds..time, "${end.statistics} in $time")
        assertTrue(end.statistics.shownPictures > 20 && end.statistics.receivedBytes > 0, "${end.statistics}")
        assertNotNull(end.statistics.startDelay)
        assertEquals(end.statistics, player.statistics())
        assertTrue(player.position() in 3.5.seconds..4.5.seconds, "${player.position()}")

        // The next try counts anew.
        server.trouble = { null }
        player.play()
        await("playing again") { isPlaying && isReady }
        val again = player.statistics()
        assertTrue(again.played < 1.seconds && again.stallCount == 0, "$again")
    }

    @Test
    fun theFlowEndsWithThePlayer(): Unit = runBlocking {
        val statistics = async { player.statistics(100.milliseconds).toList() }
        val progress = async { player.progress(100.milliseconds).toList() }
        player.play(Media(server.at("Clip.mp4")))
        await("over") { status == PlaybackStatus.Ended }
        val size = InstrumentationRegistry.getInstrumentation().context.assets.open("Clip.mp4").use { it.readBytes().size }
        val received = player.statistics().receivedBytes
        Log.i("XVPTest", "$received bytes came for a file of $size")
        assertTrue(received in size.toLong()..size + 200_000L, "$received of $size")
        player.close()
        val last = withTimeout(2.seconds) { statistics.await().last() }
        assertTrue(last.played > 3.7.seconds, "$last")
        val end = withTimeout(2.seconds) { progress.await().last() }
        assertTrue(end.position in 3.9.seconds..4.1.seconds, "$end")
    }
}
