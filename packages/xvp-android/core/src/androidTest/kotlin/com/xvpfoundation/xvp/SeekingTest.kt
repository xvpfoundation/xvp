package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.TimeUnit
import kotlin.random.Random
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** Seeks at the worst moments: while a server is silent, and one right after the other. */
@RunWith(AndroidJUnit4::class)
class SeekingTest {

    private val stage = StageRule()

    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(stage)

    private val server = MediaServer()

    /** While this is so, nothing arrives that plays after four seconds. */
    @Volatile private var isSilent = false

    @BeforeTest
    fun listen() {
        server.trouble = { request ->
            while (isSilent && request.isForLater) Thread.sleep(10)
            null
        }
    }

    @AfterTest
    fun close() {
        isSilent = false
        server.close()
    }

    /** Otherwise the viewer would look at a spinner for ever. */
    @Test
    fun aSeekWhileTheServerIsSilentIsAnswered(): Unit = runBlocking {
        val random = Random(5)
        XvpPlayer(InstrumentationRegistry.getInstrumentation().targetContext).use { player ->
            val _ = stage.show(player)
            suspend fun await(what: String, isSo: PlayerState.() -> Boolean) {
                val state = withTimeoutOrNull(10.seconds) { player.state.first { it.isSo() } }
                checkNotNull(state) { "Not $what, but at ${player.position()}: ${player.state.value}" }
            }
            repeat(9) { round ->
                isSilent = true
                // From here to four seconds there is always enough to begin with. With less it depends on how fast the server
                // was.
                player.play(Media(server.at("stream/master.m3u8"), id = "$round", start = 1.4.seconds))
                await("waiting for the server") { isReady && status == PlaybackStatus.Buffering }
                val isBackFirst = round % 3 == 0
                if (isBackFirst) isSilent = false
                var goal = Duration.ZERO
                repeat(random.nextInt(1, 4)) {
                    goal = random.nextInt(110).times(100).milliseconds
                    player.seekTo(goal)
                    delay(random.nextLong(80).milliseconds)
                }
                // Usually it waits for the server. With enough to play it begins, and a little is enough if the server was
                // fast until now.
                if (!isBackFirst) {
                    delay(random.nextLong(700).milliseconds)
                    val state = player.state.value
                    assertTrue(state.isSeeking || player.position() > goal, "at $goal: $state")
                    isSilent = false
                }
                await("playing at $goal") { isPlaying && !isSeeking }
                val position = player.position()
                assertTrue(position in goal..goal + 2.seconds, "at $position, not $goal")
                Log.i("XVPTest", "Round $round: plays at $position after a seek to $goal")
                isSilent = false
            }
        }
    }

    /** From Android 14 on, a decoder is told which pictures nobody sees, and opened again if it loses one after them. */
    @Test
    fun aDecoderThatWaitsForTheServerIsKept(): Unit = runBlocking {
        // Three pictures that are seen come before this part, and not every decoder gives one out for so few.
        server.trouble = { request ->
            server.answer(request).takeIf { request.first > 21_344 }?.newBuilder()?.headersDelay(4, TimeUnit.SECONDS)?.build()
        }
        TestPlayer().use { player ->
            stage.show(player)
            player.open(Media(server.at("stream/high.m3u8"), start = 3.9.seconds))
            player.awaitReady()
            val decoders = player.all.filterIsInstance<News.Decoder>().map { it.name }
            assertEquals(decoders.distinct(), decoders)
        }
    }

    @Test
    fun theSecondOfTwoSeeksIsNotAnsweredByTheFirst(): Unit = runBlocking {
        val random = Random(3)
        TestPlayer().use { player ->
            stage.show(player)
            player.open(Media("file:///android_asset/stream/master.m3u8"), plays = false)
            player.awaitReady()
            val places = listOf(1.seconds, 3.seconds, 9.seconds, 6.5.seconds)
            val looks = places.associateWith { place ->
                player.awaitReady(player.seek(place))
                delay(300.milliseconds) // the display of a busy emulator comes some pictures later
                stage.activity.look()
            }
            repeat(40) {
                val (first, second) = places.shuffled(random)
                player.seek(first)
                delay(random.nextLong(50).milliseconds)
                val number = player.seek(second)
                val start = TimeSource.Monotonic.markNow()
                var count = 0
                while (player.now.ready != number) {
                    check(start.elapsedNow() < 10.seconds) { "No answer to a seek to $second: ${player.now}" }
                    val position = player.position ?: continue
                    count++
                    assertEquals(second, position, "after ${start.elapsedNow()}, and $first before that")
                }
                // A picture that is only late comes, and a wrong one stays.
                var nearest = Duration.ZERO
                val end = TimeSource.Monotonic.markNow() + 2.seconds
                while (nearest != second && end.hasNotPassedNow()) {
                    val sight = stage.activity.look()
                    nearest = looks.minBy { (_, look) -> look.differenceTo(sight) }.key
                    if (nearest != second) Log.i("XVPTest", "LATE $nearest and not $second, after $first")
                }
                assertEquals(second, nearest, "The picture is another one, after $first and $count looks")
            }
        }
    }

    private fun Bitmap.differenceTo(other: Bitmap): Long {
        var sum = 0L
        for (y in 0 until height step 4) for (x in 0 until width step 4) {
            val (one, two) = getPixel(x, y) to other.getPixel(x, y)
            for (shift in listOf(0, 8, 16)) sum += kotlin.math.abs((one shr shift and 0xff) - (two shr shift and 0xff))
        }
        return sum
    }
}
