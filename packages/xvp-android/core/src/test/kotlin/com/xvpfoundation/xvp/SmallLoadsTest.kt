package com.xvpfoundation.xvp

import java.nio.ByteBuffer
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class SmallLoadsTest {
    private val files = LocalFiles(RuntimeEnvironment.getApplication())

    /** What becomes of these bytes if somebody expects a text, and how many of them were loaded. */
    private fun load(bytes: ByteArray, piece: Int, most: Int = 1 shl 20): Pair<SmallFile?, Int> = runBlocking {
        var loaded = 0
        val loader = MediaLoader { _, sink ->
            sink.respond(200, emptyMap(), null)
            for (from in bytes.indices step piece) {
                val size = minOf(piece, bytes.size - from)
                loaded = from + size
                sink.write(ByteBuffer.wrap(bytes, from, size))
            }
        }
        loader.loadText(MediaRequest("https://a.example/file", RequestPurpose.Subtitles), files, most) to loaded
    }

    private fun assertText(bytes: ByteArray) {
        for (piece in listOf(1, 3, 8192)) assertContentEquals(bytes, assertNotNull(load(bytes, piece).first).bytes)
    }

    @Test
    fun aTextIsATextInEveryAlphabet() {
        val words = "1\n00:00:01,000 --> 00:00:02,000\nGrüße, 今日は\n"
        assertText(words.encodeToByteArray())
        assertText(words.toByteArray(Charsets.UTF_16BE).let { byteArrayOf(-2, -1) + it })
        assertText(words.toByteArray(Charsets.UTF_16LE).let { byteArrayOf(-1, -2) + it })
        assertText("a".encodeToByteArray())
        assertText(byteArrayOf())
    }

    @Test
    fun onlyDiscSubtitlesKeepTheirBytes(): Unit = runBlocking {
        val request = MediaRequest("https://a.example/file", RequestPurpose.Subtitles)
        val disc = byteArrayOf(80, 71, 0, -1, 0, 0, 1, 2, 3, 4, 22, 0, 1)
        val wide = "字幕".toByteArray(Charsets.UTF_16)
        for (piece in listOf(1, 2, 8192)) {
            suspend fun read(file: ByteArray): Answer {
                val loader = MediaLoader { _, target ->
                    val sink = SubtitleSink(target, "en")
                    sink.respond(200, mapOf("Content-Length" to file.size.toString()))
                    for (at in file.indices step piece) {
                        sink.write(ByteBuffer.wrap(file, at, minOf(piece, file.size - at)))
                    }
                    sink.finish()
                }
                return loader.answer(request)
            }
            assertContentEquals(disc, read(disc).bytes)
            assertContentEquals("字幕".encodeToByteArray(), read(wide).bytes)
            val label = "PG rated captions"
            val older = (label + "é").toByteArray(Charsets.ISO_8859_1)
            assertContentEquals((label + "é").encodeToByteArray(), read(older).bytes)
            assertNull(read(wide).headers["Content-Length"])
            assertContentEquals(byteArrayOf(80), read(byteArrayOf(80)).bytes)
            assertContentEquals(byteArrayOf(), read(byteArrayOf()).bytes)
            assertFailsWith<XvpException.Damaged> { read(byteArrayOf(80, 0, 0)) }
            assertNull(load(disc, piece).first)
        }
    }

    @Test
    @OptIn(InternalXvpApi::class)
    fun aDiscFileGoesStraightThroughAndStopsAtTheLimit(): Unit = runBlocking {
        var sent = 0
        val target = object : MediaSink {
            override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) = Unit

            override suspend fun write(bytes: ByteBuffer) {
                sent += bytes.remaining()
                bytes.skip()
            }
        }
        val sink = SubtitleSink(target, null)
        val piece = ByteArray(1 shl 20)
        "PG".encodeToByteArray().copyInto(piece)
        repeat(32) {
            sink.write(ByteBuffer.wrap(piece))
            assertEquals((it + 1) * piece.size, sent)
        }
        assertFailsWith<XvpException.Damaged> { sink.write(ByteBuffer.wrap(byteArrayOf(0))) }
        assertEquals(32 shl 20, sent)
    }

    @Test
    fun aFilmIsNoTextHoweverItArrives() {
        // An MP4, an MP3, the same with a strange beginning, and something whose first zero comes late.
        val mp4 = byteArrayOf(0, 0, 0, 24) + "ftypisom".encodeToByteArray()
        val mp3 = byteArrayOf(-1, -5, -112, 0)
        val strange = byteArrayOf(-1, -1, 0)
        val late = ByteArray(50_000) { 'x'.code.toByte() } + byteArrayOf(0)
        for (beginning in listOf(mp4, mp3, strange, late)) {
            for (piece in listOf(1, 700, 8192)) {
                val (text, loaded) = load(beginning + ByteArray(500_000), piece)
                assertNull(text)
                // It does not go on for long.
                assertEquals(true, loaded <= beginning.size + 8192, "$loaded")
            }
        }
    }

    @Test
    fun nobodyReadsATextWithoutAnEnd() {
        val endless = ByteArray(300_000) { 'x'.code.toByte() }
        assertNull(load(endless, piece = 8192, most = 100_000).first)
        assertNotNull(load(endless, piece = 8192, most = 300_000).first)
    }
}
