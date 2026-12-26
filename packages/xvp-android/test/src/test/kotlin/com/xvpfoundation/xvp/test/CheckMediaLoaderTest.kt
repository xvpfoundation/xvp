package com.xvpfoundation.xvp.test

import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.MediaRequest
import com.xvpfoundation.xvp.MediaSink
import java.io.IOException
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import kotlin.random.Random
import kotlin.test.Test
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext

class CheckMediaLoaderTest {

    private val film = Random(0).nextBytes(100_000)

    /** Does everything as it should. */
    private suspend fun answer(request: MediaRequest, sink: MediaSink) {
        val part = request.part()
        sink.respond(status(request), headers(part, request))
        if (!request.isHeadOnly) for (piece in pieces(part)) sink.write(piece)
    }

    private fun MediaRequest.part(): IntRange =
        range?.let { it.first.toInt()..minOf(it.last, film.size - 1L).toInt() } ?: film.indices

    private fun status(request: MediaRequest) = if (request.range == null) 200 else 206

    private fun headers(part: IntRange, request: MediaRequest) =
        mapOf("content-length" to "${part.count()}") +
            if (request.range == null) emptyMap() else mapOf("content-range" to "bytes ${part.first}-${part.last}/${film.size}")

    private fun pieces(part: IntRange) =
        part.step(30_000).map { ByteBuffer.wrap(film, it, minOf(30_000, part.last - it + 1)) }

    // Good ones

    @Test
    fun aGoodLoaderPasses() = runTest { checkMediaLoader(::answer, URI, film) }

    @Test
    fun aFileCanBeVerySmall() = runTest {
        for (size in 1..5) {
            val file = film.copyOf(size)
            val loader = MediaLoader { request, sink ->
                val range = request.range ?: 0L..<size
                val part = range.first.toInt()..minOf(range.last, size - 1L).toInt()
                val headers = mapOf("Content-Range" to "bytes ${part.first}-${part.last}/$size")
                sink.respond(status(request), if (request.range == null) emptyMap() else headers)
                sink.write(ByteBuffer.wrap(file, part.first, part.count()))
            }
            checkMediaLoader(loader, URI, file)
        }
    }

    @Test
    fun itMayBlockAndUseOneBufferForAll() = runTest {
        val loader = MediaLoader { request, sink ->
            val part = request.part()
            Thread.sleep(5)
            sink.respond(status(request), headers(part, request))
            val buffer = ByteBuffer.allocateDirect(10_000)
            for (at in part step 10_000) {
                buffer.clear()
                buffer.put(film, at, minOf(10_000, part.last - at + 1)).flip()
                sink.write(buffer)
            }
        }
        checkMediaLoader(loader, URI, film)
    }

    @Test
    fun theSizeMayComeFromARequestOfItsOwn() = runTest {
        val loader = MediaLoader { request, sink ->
            val part = request.part()
            sink.respond(status(request), headers(part, request) - "content-range")
            if (!request.isHeadOnly) for (piece in pieces(part)) sink.write(piece)
        }
        checkMediaLoader(loader, URI, film)
    }

    /** It asks a real server, and there the clock of the test must not run away. */
    @Test
    fun aLoaderMayBeSlow() = runTest {
        val loader = MediaLoader { request, sink ->
            withContext(Dispatchers.IO) { delay(20.milliseconds) }
            answer(request, sink)
        }
        val start = TimeSource.Monotonic.markNow()
        checkMediaLoader(loader, URI, film)
        assertTrue(start.elapsedNow() < 5.seconds)
    }

    // Bad ones

    @Test
    fun aRangeThatIsIgnored() =
        breaks("Pass MediaRequest.range on") { request, sink -> answer(request.copy(range = null), sink) }

    @Test
    fun aPartWithTheStatusOfAll() =
        breaks("the status 200, which means all of the file") { request, sink ->
            sink.respond(200)
            pieces(request.part()).forEach { sink.write(it) }
        }

    @Test
    fun anErrorOfTheServer() = breaks("The status for all of a file is 200, not 404") { _, sink -> sink.respond(404) }

    @Test
    fun aRangeThatIsOneByteShort() =
        breaks("but 33334 are wanted") { request, sink ->
            answer(request.copy(range = request.range?.let { it.first..<it.last }), sink)
        }

    @Test
    fun wrongBytes() =
        breaks("Byte 0 of the file is a wrong one") { _, sink ->
            sink.respond(200)
            sink.write(ByteBuffer.allocate(film.size))
        }

    @Test
    fun aWrongContentRange() =
        breaks("The header Content-Range is \"bytes 0-33333/100000\", not \"bytes 0-33333/33334\"") { request, sink ->
            val part = request.part()
            sink.respond(status(request), mapOf("Content-Range" to "bytes ${part.first}-${part.last}/${part.count()}"))
            pieces(part).forEach { sink.write(it) }
        }

    @Test
    fun aWrongContentLength() =
        breaks("The header Content-Length is \"100000\", not \"5\"") { request, sink ->
            sink.respond(200, mapOf("Content-Length" to "5"))
            pieces(request.part()).forEach { sink.write(it) }
        }

    @Test
    fun nobodyLearnsTheSize() =
        breaks("Nobody learns how long the file is") { request, sink ->
            sink.respond(status(request))
            if (!request.isHeadOnly) pieces(request.part()).forEach { sink.write(it) }
        }

    @Test
    fun noAnswer() = breaks("It returns and has not called MediaSink.respond") { _, _ -> }

    @Test
    fun twoAnswers() =
        breaks("It calls MediaSink.respond twice") { request, sink ->
            sink.respond(100)
            answer(request, sink)
        }

    @Test
    fun bytesBeforeTheAnswer() =
        breaks("It calls MediaSink.write before MediaSink.respond") { request, sink ->
            pieces(request.part()).forEach { sink.write(it) }
            sink.respond(200)
        }

    @Test
    fun severalPiecesAtOnce() =
        breaks("It calls MediaSink twice at the same time") { request, sink ->
            val part = request.part()
            sink.respond(status(request), headers(part, request))
            // They come in the right order, as long as nobody waits.
            coroutineScope { pieces(part).map { async(Dispatchers.Unconfined) { sink.write(it) } }.awaitAll() }
        }

    @Test
    fun aBufferThatChangesTooEarly() =
        breaks("It changes the buffer before MediaSink.write returns") { request, sink ->
            val part = request.part()
            sink.respond(status(request), headers(part, request))
            val bytes = film.copyOfRange(part.first, part.last + 1)
            coroutineScope {
                val writing = launch(Dispatchers.Unconfined) { sink.write(ByteBuffer.wrap(bytes)) }
                if (writing.isActive) bytes[0]++
            }
        }

    @Test
    fun onlyOneRequestAtATime() {
        val turn = Mutex()
        breaks("no other one gets its answer") { request, sink -> turn.withLock { answer(request, sink) } }
    }

    @Test
    fun anExceptionShowsItsReason() {
        val reason = IOException("The server is not there")
        val error = broken { _, _ -> throw reason }
        assertEquals("It throws an exception", error.message)
        // Coroutines can put a copy around an exception.
        assertTrue(generateSequence<Throwable>(error) { it.cause }.any { it === reason })
    }

    @Test
    fun itNeverEnds() = breaks("It does not return") { _, _ -> awaitCancellation() }

    /** A thread that nobody can wake up. The test goes on without it. */
    @Test
    fun itHangs() {
        val latch = CountDownLatch(1)
        breaks("It does not return") { _, _ -> latch.await() }
        latch.countDown()
    }

    @Test
    fun itTakesACancellationForAMistake() =
        breaks("Let each CancellationException pass") { request, sink ->
            val part = request.part()
            sink.respond(status(request), headers(part, request))
            for (piece in pieces(part)) {
                try {
                    sink.write(piece)
                } catch (_: Exception) {
                    sink.write(piece)
                }
            }
        }

    @Test
    fun itDoesNotCareAboutCancelling() =
        breaks("It does not end when it is cancelled") { request, sink ->
            try {
                answer(request, sink)
            } catch (_: CancellationException) {
                withContext(NonCancellable) { delay(1.seconds) }
            }
        }

    @Test
    fun itReturnsTooEarly() {
        val elsewhere = CoroutineScope(Dispatchers.IO)
        breaks("load has returned") { request, sink ->
            sink.respond(status(request))
            val _ = elsewhere.launch { delay(5); pieces(request.part()).forEach { sink.write(it) } }
        }
    }

    private fun breaks(rule: String, loader: MediaLoader): Unit = assertContains(broken(loader).message.orEmpty(), rule)

    private fun broken(loader: MediaLoader): AssertionError {
        var error: AssertionError? = null
        runTest { error = assertFailsWith { checkMediaLoader(loader, URI, film, patience = 100.milliseconds) } }
        return checkNotNull(error)
    }

    private companion object {
        const val URI = "https://localhost/film.mp4"
    }
}
