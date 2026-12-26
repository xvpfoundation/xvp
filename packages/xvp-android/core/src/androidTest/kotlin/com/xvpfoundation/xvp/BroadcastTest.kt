package com.xvpfoundation.xvp

import android.net.TrafficStats
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.IOException
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** Senders without an end, on a real device: a radio station, and a television channel as a transport stream. */
@RunWith(AndroidJUnit4::class)
class BroadcastTest {

    private val stage = StageRule()

    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(stage)

    private val sender = Sender()
    private val player = TestPlayer()

    @AfterTest
    fun close(): Unit = runBlocking {
        player.close()
        player.engine.awaitClosed()
        sender.close()
    }

    @Test
    fun aStationSaysWhatPlaysAndSurvivesABreak(): Unit = runBlocking {
        player.open(sender.at("station"))
        player.await("a song") { about?.tags?.get("title").orEmpty().startsWith("Song") }
        assertEquals("Radio Été", player.now.about?.tags?.get("artist"))
        survivesABreak()
    }

    @Test
    fun aChannelShowsItsPicturesAndSurvivesABreak(): Unit = runBlocking {
        stage.show(player)
        player.open(sender.at("channel"))
        player.await("pictures and sound") { size != null && decoders.size == 2 }
        val shown = player.engine.statistics().shownPictures
        survivesABreak()
        // It has 24 of them in a second.
        val more = player.engine.statistics().shownPictures - shown
        assertTrue(more > 200, "$more")
    }

    private suspend fun survivesABreak() {
        player.awaitPhase(News.Status.Phase.Playing)
        assertTrue(assertNotNull(player.now.timeline).isLive)
        player.awaitPosition(5.seconds)
        assertEquals(1, sender.connections.size)
        sender.breakOff()
        // What was ahead is over long before that.
        player.awaitPosition(15.seconds, patience = 13.seconds)
        assertEquals(2, sender.connections.size)
        val phases = player.all.filterIsInstance<News.Status>().map { it.phase }
        assertEquals(News.Status.Phase.Playing, phases.last(), "$phases")
        assertEquals(1, phases.count { it == News.Status.Phase.Playing }, "$phases")
        assertNull(player.now.failure)
    }
}

/** Sends the same few seconds again and again, as fast as they are played, and two of them at once at first. */
internal class Sender : AutoCloseable {
    private val assets = InstrumentationRegistry.getInstrumentation().context.assets
    private val server = ServerSocket(0)
    private val born = TimeSource.Monotonic.markNow()

    val connections = CopyOnWriteArrayList<Socket>()

    init {
        serve {
            while (true) {
                val connection = server.accept()
                connections += connection
                serve { connection.use(::answer) }
            }
        }
    }

    fun at(name: String, host: String = "localhost"): String = "http://$host:${server.localPort}/$name"

    /** Everybody loses the connection. */
    fun breakOff(): Unit = connections.forEach(Socket::close)

    private fun serve(work: () -> Unit) {
        val _ = thread {
            TrafficStats.setThreadStatsTag(1)
            try {
                work()
            } catch (_: IOException) {
                // One of both has closed it.
            }
        }
    }

    private fun answer(connection: Socket) {
        val request = connection.getInputStream().bufferedReader().lineSequence().takeWhile(String::isNotEmpty).toList()
        val isStation = "station" in request.first()
        val media = assets.open(if (isStation) "live/station.aac" else "live/channel.ts").use { it.readBytes() }
        val lasts = if (isStation) 4.011.seconds else 2.seconds
        val asksForSongs = request.any { it.equals("icy-metadata: 1", ignoreCase = true) }
        val headers = if (isStation && asksForSongs) "icy-name: Radio Été\r\nicy-metaint: $INTERVAL\r\n" else ""
        val output = connection.getOutputStream()
        output.write("HTTP/1.0 200 OK\r\nContent-Type: application/octet-stream\r\n$headers\r\n".encodeToByteArray())
        fun due(at: Duration) = (at / lasts * media.size).toLong()
        val first = due(born.elapsedNow())
        var sent = 0L
        while (true) {
            val due = due(born.elapsedNow() + 2.seconds) - first
            while (sent < due) {
                val left = if (headers.isEmpty()) due - sent else minOf(due - sent, INTERVAL - sent % INTERVAL)
                val from = ((first + sent) % media.size).toInt()
                val count = minOf(left, (media.size - from).toLong()).toInt()
                output.write(media, from, count)
                sent += count
                if (headers.isNotEmpty() && sent % INTERVAL == 0L) output.write(song(sent / INTERVAL))
            }
            Thread.sleep(50)
        }
    }

    /** Every fourth of these places has a text, and the others say that nothing has changed. */
    private fun song(number: Long): ByteArray {
        if (number % 4 != 1L) return byteArrayOf(0)
        val text = "StreamTitle='Song ${number / 4}';".encodeToByteArray()
        val size = (text.size + 15) / 16
        return byteArrayOf(size.toByte()) + text.copyOf(size * 16)
    }

    override fun close() {
        server.close()
        breakOff()
    }

    private companion object {
        const val INTERVAL = 8_000L
    }
}
