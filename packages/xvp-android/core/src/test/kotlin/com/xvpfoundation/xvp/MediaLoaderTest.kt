package com.xvpfoundation.xvp

import java.io.IOException
import java.nio.ByteBuffer
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext

/** What an app builds from a loader. */
@OptIn(ExperimentalCoroutinesApi::class)
class MediaLoaderTest {

    /** Answers with the header of the token, and refuses all tokens but the good one. */
    private class Guarded(private val good: String = "new") : MediaLoader {
        val requests = mutableListOf<MediaRequest>()

        override suspend fun load(request: MediaRequest, sink: MediaSink) {
            requests += request
            delay(10)
            if (request.headers["Token"] == good) {
                sink.respond(200, mapOf("X" to "yes"))
                sink.write(ByteBuffer.wrap(byteArrayOf(1)))
            } else {
                sink.respond(401, mapOf("X" to "no"))
                sink.write(ByteBuffer.wrap(byteArrayOf(9)))
            }
        }
    }

    private fun MediaRequest.withToken(token: String) = copy(headers = headers + ("Token" to token))

    @Test
    fun onlyAStackOfOursIsPreparedAhead() {
        fun MediaLoader.wrapped() = preparing { it }.withBytes("vault") { ByteSource(byteArrayOf()) }
        assertSame(SystemLoader.Usual, MediaLoader.System.wrapped().system)
        assertSame(SystemLoader.Private, MediaLoader.Private.system)
        assertNull(Guarded().wrapped().system)
    }

    @Test
    fun aRequestIsPreparedBeforeItGoesOut() = runTest {
        val guarded = Guarded()
        val answer = guarded.preparing { it.withToken("new") }.answer(MediaRequest("https://a.example/film"))
        assertEquals(200, answer.status)
        assertContentEquals(byteArrayOf(1), answer.bytes)
        assertEquals(1, guarded.requests.size)
    }

    @Test
    fun aRefusedRequestGetsANewToken() = runTest {
        var token = "old"
        val asked = mutableListOf<Boolean>()
        val loader = Guarded().preparing {
            asked += it.wasRefused
            if (it.wasRefused) token = "new"
            it.withToken(token)
        }
        val answer = loader.answer(MediaRequest("https://a.example/film"))
        assertEquals(200, answer.status)
        assertContentEquals(byteArrayOf(1), answer.bytes, "nothing of the refusal is in there")
        assertEquals(listOf(false, true), asked)
    }

    @Test
    fun oneCallGetsTheTokenForAll() = runTest {
        var token = "old"
        var renewals = 0
        val loader = Guarded().preparing {
            if (it.wasRefused) {
                renewals++
                delay(100)
                token = "new"
            }
            it.withToken(token)
        }
        val answers = List(5) { async { loader.answer(MediaRequest("https://a.example/$it")) } }.awaitAll()
        assertTrue(answers.all { it.status == 200 })
        assertEquals(1, renewals)
    }

    @Test
    fun anotherOneGetsTheTokenIfTheFirstOneIsCancelled() = runTest {
        var token = "old"
        val renewals = mutableListOf<String>()
        val loader = Guarded().preparing {
            if (it.wasRefused) {
                renewals += it.uri
                delay(100)
                token = "new"
            }
            it.withToken(token)
        }
        val first = launch { val _ = loader.answer(MediaRequest("https://a.example/1")) }
        val second = async { loader.answer(MediaRequest("https://a.example/2")) }
        testScheduler.advanceTimeBy(50)
        runCurrent()
        first.cancel()
        assertEquals(200, second.await().status)
        assertEquals(listOf("https://a.example/1", "https://a.example/2"), renewals)
    }

    @Test
    fun theSameRequestIsNotSentTwice() = runTest {
        val guarded = Guarded()
        val answer = guarded.preparing { it.withToken("old") }.answer(MediaRequest("https://a.example/film"))
        assertEquals(401, answer.status)
        assertEquals("no", answer.headers["X"])
        assertEquals(1, guarded.requests.size)
    }

    @Test
    fun aSecondRefusalIsTheAnswer() = runTest {
        val guarded = Guarded()
        var number = 0
        val answer = guarded.preparing { it.withToken("wrong${number++}") }.answer(MediaRequest("https://a.example/film"))
        assertEquals(401, answer.status)
        assertEquals(2, guarded.requests.size)
    }

    @Test
    fun whatAnAppThrowsGoesThrough() = runTest {
        val loader = Guarded().preparing { error("signed out") }
        assertFailsWith<IllegalStateException> { val _ = loader.answer(MediaRequest("https://a.example/film")) }
    }

    @Test
    fun aRedirectIsPreparedByAllFromTheOutsideIn() = runTest {
        val seen = mutableListOf<String>()
        val loader =
            MediaLoader { request, sink ->
                val next = checkNotNull(currentCoroutineContext()[Redirects]).prepare(request.copy(uri = "https://b.example/"))
                sink.respond(200, next.headers, next.uri)
            }
                .preparing { it.copy(headers = it.headers + ("Inner" to it.headers.keys.joinToString())).also { seen += "inner" } }
                .preparing { it.copy(headers = it.headers + ("Outer" to "")).also { seen += "outer" } }
        val answer = loader.answer(MediaRequest("https://a.example/film"))
        assertEquals(listOf("outer", "inner", "outer", "inner"), seen)
        assertEquals("https://b.example/", answer.uri)
    }

    // Bytes of the app.

    private class Counted(private val bytes: ByteArray, private val isKnown: Boolean = true) : ByteSource {
        var isClosed = false
        var reads = 0
        private var isReading = false

        override val size: Long? = bytes.size.toLong().takeIf { isKnown }

        override suspend fun read(position: Long, into: ByteBuffer): Int {
            check(!isReading) { "two at once" }
            isReading = true
            delay(1)
            isReading = false
            reads++
            if (position >= bytes.size) return -1
            val count = minOf(into.remaining(), bytes.size - position.toInt(), 700)
            into.put(bytes, position.toInt(), count)
            return count
        }

        override fun close() {
            isClosed = true
        }
    }

    private val bytes = ByteArray(5000) { it.toByte() }
    private val web = MediaLoader { _, sink -> sink.respond(200) }

    @Test
    fun bytesOfTheAppAnswerAsAServerWould() = runTest {
        val loader = web.withBytes("vault") { ByteSource(bytes) }
        val all = loader.answer(MediaRequest("vault:film"))
        assertEquals(200, all.status)
        assertEquals("5000", all.headers["Content-Length"])
        assertContentEquals(bytes, all.bytes)
        val part = loader.answer(MediaRequest("VAULT:film", range = 100L..299L))
        assertEquals(206, part.status)
        assertEquals("200", part.headers["Content-Length"])
        assertEquals("bytes 100-299/5000", part.headers["Content-Range"])
        assertContentEquals(bytes.copyOfRange(100, 300), part.bytes)
        val rest = loader.answer(MediaRequest("vault:film", range = 4990..Long.MAX_VALUE))
        assertEquals("bytes 4990-4999/5000", rest.headers["Content-Range"])
        assertContentEquals(bytes.copyOfRange(4990, 5000), rest.bytes)
        val behind = loader.answer(MediaRequest("vault:film", range = 5000L..5001L))
        assertEquals(416, behind.status)
        assertEquals("bytes */5000", behind.headers["Content-Range"])
        val head = loader.answer(MediaRequest("vault:film", isHeadOnly = true))
        assertEquals("5000", head.headers["Content-Length"])
        assertEquals(0, head.bytes.size)
    }

    @Test
    fun otherAddressesGoTheirWay() = runTest {
        val loader = web.withBytes("vault") { error("not for this") }
        assertEquals(200, loader.answer(MediaRequest("https://a.example/vault:film")).status)
        assertEquals(200, loader.answer(MediaRequest("vaults:film")).status)
    }

    @Test
    fun oneItemOpensItsBytesOnce() = runTest {
        val opened = mutableListOf<Counted>()
        val loader = web.withBytes("vault") {
            delay(5)
            Counted(bytes).also(opened::add)
        }
        val shared = SharedSources()
        withContext(shared) {
            val parts = List(4) { async { loader.answer(MediaRequest("vault:film", range = it * 1000L..it * 1000L + 999)) } }
            for ((index, part) in parts.awaitAll().withIndex()) {
                assertContentEquals(bytes.copyOfRange(index * 1000, index * 1000 + 1000), part.bytes)
            }
        }
        assertEquals(1, opened.size)
        assertTrue(!opened.single().isClosed)
        shared.close()
        assertTrue(opened.single().isClosed)
    }

    @Test
    fun withoutAnItemEachRequestClosesItsBytes() = runTest {
        val opened = mutableListOf<Counted>()
        val loader = web.withBytes("vault") { Counted(bytes).also(opened::add) }
        repeat(2) { val _ = loader.answer(MediaRequest("vault:film")) }
        assertEquals(listOf(true, true), opened.map { it.isClosed })
    }

    @Test
    fun withoutASizeThereIsNoSeeking() = runTest {
        val opened = mutableListOf<Counted>()
        val loader = web.withBytes("vault") { Counted(bytes, isKnown = false).also(opened::add) }
        withContext(SharedSources()) {
            repeat(2) {
                val answer = loader.answer(MediaRequest("vault:film", range = 100L..200L))
                assertEquals(200, answer.status)
                assertEquals(emptyMap(), answer.headers)
                assertContentEquals(bytes, answer.bytes)
            }
        }
        assertEquals(listOf(true, true), opened.map { it.isClosed })
    }

    @Test
    fun bytesThatEndTooEarlyAreAMistakeOfTheApp() = runTest {
        val short = object : ByteSource {
            override val size = 10L
            override suspend fun read(position: Long, into: ByteBuffer) = -1
            override fun close() = Unit
        }
        val loader = web.withBytes("vault") { short }
        assertFailsWith<IllegalStateException> { val _ = loader.answer(MediaRequest("vault:film")) }
    }

    @Test
    fun aSchemeHasNoColon() {
        assertFailsWith<IllegalArgumentException> { val _ = web.withBytes("vault:") { ByteSource(bytes) } }
        assertFailsWith<IllegalArgumentException> { val _ = web.withBytes("") { ByteSource(bytes) } }
    }

    // Headers.

    @Test
    fun aRangeIsWrittenAsServersReadIt() {
        assertEquals("bytes=5-9", MediaRequest("a", range = 5L..9L).allHeaders()["Range"])
        assertEquals("bytes=5-", MediaRequest("a", range = 5L..Long.MAX_VALUE).allHeaders()["Range"])
    }

    @Test
    fun mediaIsNeverCompressedAndATextMayBe() {
        val packed = mapOf("accept-encoding" to "gzip", "range" to "bytes=0-1", "token" to "x")
        val media = MediaRequest("a", RequestPurpose.Media, packed).allHeaders()
        assertEquals(mapOf("Accept-Encoding" to "identity", "token" to "x"), media)
        assertEquals(mapOf("token" to "x"), MediaRequest("a", RequestPurpose.Manifest, packed).allHeaders())
        val part = MediaRequest("a", RequestPurpose.Manifest, range = 0L..1L).allHeaders()
        assertEquals("identity", part["Accept-Encoding"])
    }

    @Test
    fun aBodyHasAType() {
        val body = byteArrayOf(1)
        assertEquals("application/octet-stream", MediaRequest("a", body = body).allHeaders()["Content-Type"])
        val own = MediaRequest("a", headers = mapOf("content-type" to "text/xml"), body = body)
        assertEquals("text/xml", own.allHeaders()["Content-Type"])
    }

    @Test
    fun aLostConnectionStaysOne() = runTest {
        val loader = MediaLoader { _, _ -> throw IOException("gone") }.preparing { it }
        assertFailsWith<IOException> { val _ = loader.answer(MediaRequest("a")) }
    }

    @Test
    fun aCallerCanWaitForANewToken() = runTest {
        // While one request waits for the app, others still go out.
        val gate = CompletableDeferred<Unit>()
        val guarded = Guarded()
        val loader = guarded.preparing {
            if (it.wasRefused) gate.await()
            it.withToken(if (it.uri.endsWith("open")) "new" else if (gate.isCompleted) "new" else "old")
        }
        val waiting = async { loader.answer(MediaRequest("https://a.example/closed")) }
        assertEquals(200, loader.answer(MediaRequest("https://a.example/open")).status)
        assertTrue(waiting.isActive)
        gate.complete(Unit)
        assertEquals(200, waiting.await().status)
    }
}

/** An answer in one piece. */
internal class Answer(val status: Int, val headers: Map<String, String>, val uri: String?, val bytes: ByteArray)

@OptIn(InternalXvpApi::class)
internal suspend fun MediaLoader.answer(request: MediaRequest): Answer {
    var head: Answer? = null
    var bytes = byteArrayOf()
    load(
        request,
        object : MediaSink {
            override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) {
                check(head == null) { "two answers" }
                head = Answer(status, headers, uri, bytes)
            }

            override suspend fun write(bytes: ByteBuffer) {
                val piece = ByteArray(bytes.remaining())
                bytes.get(piece)
                merge(piece)
            }

            private fun merge(piece: ByteArray) {
                bytes += piece
            }
        },
    )
    val answer = checkNotNull(head) { "no answer" }
    return Answer(answer.status, answer.headers, answer.uri, bytes)
}
