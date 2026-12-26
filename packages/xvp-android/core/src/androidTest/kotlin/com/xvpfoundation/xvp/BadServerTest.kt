package com.xvpfoundation.xvp

import android.os.Debug
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.nio.ByteBuffer
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** Servers that break the rules of HTTP, or their word. A player says in the end what is wrong, or plays to the end. */
@RunWith(AndroidJUnit4::class)
class BadServerTest {

    /** Without a screen of the app nobody would see it, and nothing would play. */
    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(StageRule())

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val film =
        InstrumentationRegistry.getInstrumentation().context.assets.open("Clip.mp4").use { it.readBytes() }

    /** The same film with 2 MiB of nothing behind it, so that nobody asks for all of it at once. */
    private val long =
        film + ByteBuffer.allocate(8 + (2 shl 20)).putInt(8 + (2 shl 20)).put("free".encodeToByteArray()).array()

    /** What a film from this server comes to. */
    private suspend fun fateOf(name: String, path: String, answer: RawServer.Call.() -> Unit): String =
        RawServer(answer).use { server ->
            val start = TimeSource.Monotonic.markNow()
            val player = XvpPlayer(context)
            player.setMuted(true) // several of them play at once
            player.play(Media(server.at(path)))
            val end =
                withTimeoutOrNull(PATIENCE) {
                    player.state.first { it.status == PlaybackStatus.Ended || it.error != null }
                }
            val fate =
                when (val error = end?.error) {
                    null if end == null -> "hangs: ${player.state.value.status} at ${player.position()}"
                    null -> "ends"
                    is XvpException.Http -> "http ${error.status}"
                    else -> error.code
                }
            val used = Debug.getNativeHeapAllocatedSize() shr 20
            Log.i("XVPTest", "FATE $name: $fate after ${start.elapsedNow()} and ${server.count} requests, $used MB in use")
            player.close()
            withTimeoutOrNull(10.seconds) { player.awaitClosed() } ?: return "$fate, and does not close"
            fate
        }

    private fun assertFates(cases: Map<String, RawServer.Call.() -> Unit>, path: String = "film.mp4", fates: Map<String, String>): Unit =
        runBlocking {
            val found = cases.map { (name, answer) -> async { name to fateOf(name, path, answer) } }.awaitAll().toMap()
            assertEquals(fates, found)
        }

    /** The part of the film that somebody wants, told and sent as it should be. */
    private fun RawServer.Call.part(until: Int = film.size) {
        val first = from ?: return whole(until)
        val last = minOf(to ?: film.lastIndex, film.lastIndex)
        if (first > last) return begin("416 Range Not Satisfiable", "Content-Range: bytes */${film.size}")
        begin("206 Partial Content", TYPE, "Content-Length: ${last - first + 1}", "Content-Range: bytes $first-$last/${film.size}")
        say(film, first, minOf(last + 1, until))
    }

    private fun RawServer.Call.whole(until: Int = film.size) {
        begin("200 OK", TYPE, "Content-Length: ${film.size}")
        say(film, 0, until)
    }

    @Test
    fun wrongLengths() =
        assertFates(
            mapOf(
                "a length that is too long" to {
                    begin("200 OK", TYPE, "Content-Length: ${film.size + 1000}")
                    say(film)
                },
                "a length that is too short" to {
                    begin("200 OK", TYPE, "Content-Length: ${film.size / 2}")
                    say(film)
                },
                "bytes after the end of a part" to {
                    val first = from ?: 0
                    val last = minOf(to ?: film.lastIndex, film.lastIndex)
                    begin("206 Partial Content", TYPE, "Content-Range: bytes $first-$last/${film.size}")
                    say(film, first, last + 1)
                    say(ByteArray(5000))
                },
                "no length at all" to {
                    begin("200 OK", TYPE)
                    say(film)
                },
                "nothing" to { begin("200 OK", TYPE, "Content-Length: 0") },
                "a chunk that is not as long as it says" to {
                    begin("200 OK", TYPE, "Transfer-Encoding: chunked")
                    say("ffff\r\n")
                    say(film, 0, 1000)
                },
            ),
            fates =
                mapOf(
                    "a length that is too long" to "ends",
                    "a length that is too short" to "format.unsupported",
                    "bytes after the end of a part" to "ends",
                    "no length at all" to "ends",
                    "nothing" to "format.unsupported",
                    "a chunk that is not as long as it says" to "network.lost",
                ),
        )

    @Test
    fun wrongParts() =
        assertFates(
            mapOf(
                "206 for everybody" to {
                    val first = from ?: 0
                    val last = minOf(to ?: film.lastIndex, film.lastIndex)
                    begin("206 Partial Content", TYPE, "Content-Range: bytes $first-$last/${film.size}")
                    say(film, first, last + 1)
                },
                "200 for everybody" to { whole() },
                "a part without its place" to {
                    begin("206 Partial Content", TYPE)
                    say(film, from ?: 0)
                },
                "another part than the one that was asked for" to {
                    begin("206 Partial Content", TYPE, "Content-Range: bytes 0-999/${film.size}", "Content-Length: 1000")
                    say(film, 0, 1000)
                },
                "a part of a file whose size it does not tell" to {
                    val first = from ?: 0
                    val last = minOf(to ?: film.lastIndex, film.lastIndex)
                    if (isHead) {
                        begin("200 OK", TYPE, "Content-Length: ${film.size}", "Accept-Ranges: bytes")
                    } else {
                        begin("206 Partial Content", TYPE, "Content-Range: bytes $first-$last/*")
                        say(film, first, last + 1)
                    }
                },
                "more than anybody has asked for" to {
                    val first = from ?: 0
                    begin("206 Partial Content", TYPE, "Content-Range: bytes $first-${long.lastIndex}/${long.size}")
                    say(long, first)
                },
                "416 for every part" to {
                    if (from == null) whole() else begin("416 Range Not Satisfiable", "Content-Length: 0")
                },
            ),
            fates =
                mapOf(
                    "206 for everybody" to "ends",
                    "200 for everybody" to "ends",
                    "a part without its place" to "media.damaged",
                    "another part than the one that was asked for" to "media.damaged",
                    "a part of a file whose size it does not tell" to "ends",
                    "more than anybody has asked for" to "media.damaged",
                    "416 for every part" to "media.damaged",
                ),
        )

    @Test
    fun brokenConnections() =
        assertFates(
            mapOf(
                "one that breaks once" to { if (number == 1) part(until = film.size / 2).also { reset() } else part() },
                "one that breaks again and again" to {
                    part(until = minOf(film.size, (from ?: 0) + film.size / 5))
                    reset()
                },
                "one that breaks at once" to { reset() },
                "one that ends without an answer" to {},
                "one that speaks something else" to { say("SSH-2.0-OpenSSH_9.9\r\n") },
            ),
            fates =
                mapOf(
                    "one that breaks once" to "ends",
                    "one that breaks again and again" to "ends",
                    "one that breaks at once" to "network.lost",
                    "one that ends without an answer" to "network.lost",
                    "one that speaks something else" to "network.lost",
                ),
        )

    @Test
    fun wrongAnswers() =
        assertFates(
            mapOf(
                "401" to { begin("401 Unauthorized", "WWW-Authenticate: Basic realm=\"x\"", "Content-Length: 0") },
                "404" to { begin("404 Not Found", "Content-Length: 0") },
                "503 for a moment" to {
                    if (number == 1) begin("503 Service Unavailable", "Retry-After: 1", "Content-Length: 0") else part()
                },
                "204" to { begin("204 No Content") },
                "304" to { begin("304 Not Modified") },
                "a page" to {
                    begin("200 OK", "Content-Type: text/html")
                    say("<!doctype html><html><body>Log in to the network of this hotel</body></html>")
                },
            ),
            fates =
                mapOf(
                    "401" to "http 401",
                    "404" to "http 404",
                    "503 for a moment" to "ends",
                    "204" to "http 204",
                    "304" to "http 304",
                    "a page" to "format.unsupported",
                ),
        )

    @Test
    fun circlesAndEndlessThings() =
        assertFates(
            mapOf(
                "a redirect that leads to the next one" to {
                    begin("302 Found", "Location: /${path.filter(Char::isDigit).toIntOrNull()?.plus(1) ?: 1}", "Content-Length: 0")
                },
                "a header that never ends" to {
                    say("HTTP/1.1 200 OK\r\n")
                    for (line in 0..10_000) {
                        say("X-$line: a\r\n")
                        Thread.sleep(50)
                    }
                },
                "bytes that never end" to {
                    begin("200 OK", TYPE)
                    val noise = ByteArray(65536) { (it * 7).toByte() }
                    repeat(3000) { say(noise) }
                },
                "a film that comes in drops" to {
                    val first = from ?: 0
                    val last = minOf(to ?: film.lastIndex, film.lastIndex)
                    begin("206 Partial Content", TYPE, "Content-Range: bytes $first-$last/${film.size}")
                    for (at in first..last step 2000) {
                        say(film, at, minOf(at + 2000, last + 1))
                        Thread.sleep(50)
                    }
                },
                "a packed film that is none" to {
                    begin("200 OK", TYPE, "Content-Encoding: gzip")
                    say(film)
                },
            ),
            fates =
                mapOf(
                    "a redirect that leads to the next one" to "network.lost",
                    "a header that never ends" to "network.timeout",
                    "bytes that never end" to "format.unsupported",
                    "a film that comes in drops" to "ends",
                    "a packed film that is none" to "network.lost",
                ),
        )

    @Test
    fun badPlaylists() =
        assertFates(
            mapOf(
                "a list that never ends" to {
                    begin("200 OK", "Content-Type: application/vnd.apple.mpegurl")
                    say("#EXTM3U\n#EXT-X-TARGETDURATION:4\n")
                    val lines = "#EXTINF:4,\npart.ts\n".repeat(5000)
                    repeat(1000) { say(lines) }
                },
                "a list of nothing" to {
                    begin("200 OK", "Content-Type: application/vnd.apple.mpegurl")
                    say("#EXTM3U\n")
                },
                "a list whose parts are not there" to {
                    if (path.endsWith("m3u8")) {
                        begin("200 OK", "Content-Type: application/vnd.apple.mpegurl")
                        say("#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\none.ts\n#EXTINF:4,\ntwo.ts\n#EXT-X-ENDLIST\n")
                    } else {
                        begin("404 Not Found", "Content-Length: 0")
                    }
                },
                "a list of itself" to {
                    begin("200 OK", "Content-Type: application/vnd.apple.mpegurl")
                    say("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\n${path.drop(1)}\n")
                },
            ),
            path = "list.m3u8",
            fates =
                mapOf(
                    "a list that never ends" to "media.damaged",
                    "a list of nothing" to "media.damaged",
                    "a list whose parts are not there" to "http 404",
                    "a list of itself" to "media.damaged",
                ),
        )

    private companion object {
        const val TYPE = "Content-Type: video/mp4"

        /** After this a viewer has long gone. */
        val PATIENCE = 50.seconds
    }
}
