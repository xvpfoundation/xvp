@file:JvmName("CheckMediaLoaderKt")

package com.xvpfoundation.xvp.test

import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.MediaRequest
import com.xvpfoundation.xvp.MediaSink
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Checks a loader of your own the way a player uses it: all of [uri], parts of it, several at once, and cancelling. It
 * runs in real time, also inside of `runTest`.
 *
 * @param expected all bytes that are at [uri]
 * @throws AssertionError with the first rule of [MediaLoader.load] that it breaks
 */
public suspend fun checkMediaLoader(loader: MediaLoader, uri: String, expected: ByteArray): Unit =
    checkMediaLoader(loader, uri, expected, patience = 10.seconds)

/** @param patience whoever says nothing for so long will never say anything */
internal suspend fun checkMediaLoader(loader: MediaLoader, uri: String, expected: ByteArray, patience: Duration) {
    require(expected.isNotEmpty()) { "Nothing can be checked with a file that is empty" }
    // Not a child of the caller, because a loader that never ends would keep the test from ending, too.
    val scope = CoroutineScope(Job() + Dispatchers.IO)
    try {
        // The clock of runTest would run away while the loader waits for a server.
        withContext(Dispatchers.IO) { LoaderCheck(loader, uri, expected, patience, scope).run() }
    } finally {
        scope.cancel()
    }
}

private class LoaderCheck(
    private val loader: MediaLoader,
    private val uri: String,
    private val expected: ByteArray,
    private val patience: Duration,
    private val scope: CoroutineScope,
) {
    private val loads = ArrayList<Load>()

    /** What a player asks for: how the file begins, something in the middle, how it ends, and more than there is. */
    private val parts: List<LongRange> =
        (expected.size - 1L).let { listOf(0..it / 3, it / 3..it * 2 / 3, it..it, it / 2..it + 100_000) }

    suspend fun run() {
        checkAll(load(MediaRequest(uri)).finish())
        checkParts()
        checkSeveral()
        checkCancelling()
        // Somebody could have written something later.
        loads.forEach { it.throwMistake() }
    }

    private suspend fun checkParts() {
        for (part in parts) checkPart(load(MediaRequest(uri, range = part)).finish(), part)
        if (loads.any { it.saysSize }) return
        // Then the player asks once more, only for that.
        val load = load(MediaRequest(uri, isHeadOnly = true)).finish()
        rule(load.bytes.isEmpty()) { "It sends bytes, although MediaRequest.isHeadOnly is set" }
        rule(load.status == 200 && load.length == expected.size) {
            "Nobody learns how long the file is, so there is no seeking. Answer a part with the header Content-Range"
        }
    }

    /** A player reads sound and picture from two places at the same time, and lets the one wait that it has enough of. */
    private suspend fun checkSeveral() {
        val slow = load(MediaRequest(uri), waits = true)
        slow.awaitPiece()
        for ((part, load) in parts.map { it to load(MediaRequest(uri, range = it)) }) {
            checkPart(load.finish("While MediaSink.write waits for one request, no other one gets its answer"), part)
        }
        slow.goOn()
        checkAll(slow.finish("It does not go on after MediaSink.write has let it wait"))
    }

    private suspend fun checkCancelling() {
        val load = load(MediaRequest(uri), waits = true)
        load.awaitPiece()
        load.cancel()
        // A viewer who drags the slider cancels before there is an answer.
        load(MediaRequest(uri)).cancel()
        // Nothing of that may be in the way of the next one.
        checkAll(load(MediaRequest(uri)).finish())
    }

    private suspend fun checkAll(load: Load) {
        rule(load.status == 200) { "The status for all of a file is 200, not ${load.status}" }
        checkBytes(load, expected.indices)
    }

    private suspend fun checkPart(load: Load, part: LongRange) {
        val wanted = part.first.toInt()..minOf(part.last, expected.size - 1L).toInt()
        // Some servers do this if the part is all there is.
        if (load.status == 200 && wanted == expected.indices) return checkAll(load)
        rule(load.status != 200) {
            "It answers a request for a part with the status 200, which means all of the file. Pass MediaRequest.range " +
                "on, and answer 206. Otherwise each seek loads the file from its beginning"
        }
        rule(load.status == 206) { "The status for a part is 206, not ${load.status}" }
        checkBytes(load, wanted)
        val range = load.header("Content-Range") ?: return
        val right = "bytes ${wanted.first}-${wanted.last}/"
        rule(range == right + expected.size || range == "$right*") {
            "The header Content-Range is \"$right${expected.size}\", not \"$range\""
        }
    }

    private suspend fun checkBytes(load: Load, wanted: IntRange) {
        val count = wanted.count()
        // Perhaps the rest is still on its way.
        if (load.bytes.size < count) load.awaitMistake()
        val bytes = load.bytes
        rule(bytes.size == count) { "It sends ${bytes.size} bytes, but $count are wanted" }
        val wrong = bytes.indices.find { bytes[it] != expected[wanted.first + it] }
        rule(wrong == null) { "Byte ${wanted.first + (wrong ?: 0)} of the file is a wrong one" }
        rule(load.length == null || load.length == count) {
            "The header Content-Length is \"$count\", not \"${load.header("Content-Length")}\""
        }
    }

    private fun load(request: MediaRequest, waits: Boolean = false): Load {
        val load = Load(CompletableDeferred<Unit>().takeIf { waits })
        loads += load
        load.start(request)
        return load
    }

    /** One request, and what the loader does with it. Stands where the player is otherwise. */
    @OptIn(InternalXvpApi::class)
    private inner class Load(private val room: CompletableDeferred<Unit>?) : MediaSink {
        private var job: Job? = null
        private val firstPiece = CompletableDeferred<Unit>()
        private val isBusy = AtomicBoolean()
        private val pieces = ByteArrayOutputStream()
        private var headers = emptyMap<String, String>()
        @Volatile private var isOver = false
        @Volatile private var isCancelled = false
        @Volatile private var failure: Throwable? = null
        @Volatile private var mistake: AssertionError? = null

        /** Whether the loader has heard that nobody needs this any more. */
        @Volatile private var isTold = false

        var status: Int? = null
            private set

        val bytes: ByteArray
            get() = pieces.toByteArray()

        val length: Int?
            get() = header("Content-Length")?.toIntOrNull()

        val saysSize: Boolean
            get() = header("Content-Range")?.endsWith("/${expected.size}") == true

        fun header(name: String): String? = headers.entries.find { it.key.equals(name, ignoreCase = true) }?.value

        fun start(request: MediaRequest) {
            job =
                scope.launch {
                    try {
                        loader.load(request, this@Load)
                    } catch (error: Throwable) {
                        // Also what is no Exception, so that the test shows it.
                        failure = error
                    }
                    isOver = true
                }
        }

        override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) = call {
            if (this.status != null) throw broken("It calls MediaSink.respond twice")
            this.status = status
            this.headers = headers.toMap()
        }

        override suspend fun write(bytes: ByteBuffer) = call {
            if (status == null) throw broken("It calls MediaSink.write before MediaSink.respond")
            val piece = bytes.copy()
            val _ = firstPiece.complete(Unit)
            room?.await()
            if (!piece.contentEquals(bytes.copy())) throw broken("It changes the buffer before MediaSink.write returns")
            pieces.write(piece)
            val _ = bytes.position(bytes.limit())
        }

        private inline fun call(block: () -> Unit) {
            if (isTold) throw broken("It goes on after it was cancelled. Let each CancellationException pass")
            if (isOver) {
                val _ = broken("It goes on after load has returned")
                // Nobody waits for whoever calls this, so an error would only end the process.
                throw CancellationException("load has returned")
            }
            if (!isBusy.compareAndSet(false, true)) throw broken("It calls MediaSink twice at the same time")
            try {
                if (isCancelled) throw CancellationException("Nobody needs it any more")
                block()
            } catch (error: CancellationException) {
                isTold = true
                throw error
            } finally {
                isBusy.set(false)
            }
        }

        /** Keeps the first [rule] that is broken, because a loader can catch what its sink throws. */
        private fun broken(rule: String): AssertionError {
            val error = AssertionError(rule)
            if (mistake == null) mistake = error
            return error
        }

        fun throwMistake() {
            mistake?.let { throw it }
        }

        suspend fun awaitMistake() {
            val _ = withTimeoutOrNull(patience) { while (mistake == null) delay(10.milliseconds) }
            throwMistake()
        }

        suspend fun awaitPiece() {
            rule(withTimeoutOrNull(patience) { firstPiece.await() } != null) { "It does not send anything" }
        }

        fun goOn() {
            val _ = room?.complete(Unit)
        }

        suspend fun finish(rule: String = "It does not return"): Load {
            val isDone = awaitEnd()
            throwMistake()
            failure?.let { throw AssertionError("It throws an exception", it) }
            rule(isDone) { rule }
            rule(status != null) { "It returns and has not called MediaSink.respond" }
            return this
        }

        suspend fun cancel() {
            isCancelled = true
            job?.cancel()
            room?.cancel()
            val isDone = awaitEnd()
            throwMistake()
            rule(isDone) { "It does not end when it is cancelled" }
        }

        /** Waits as long as something happens. */
        private suspend fun awaitEnd(): Boolean {
            while (true) {
                val before = pieces.size()
                if (withTimeoutOrNull(patience) { job?.join() } != null) return true
                if (pieces.size() == before) return false
            }
        }
    }

    private inline fun rule(isKept: Boolean, rule: () -> String) {
        if (!isKept) throw AssertionError(rule())
    }
}

/** What is still to be read. The buffer stays as it is. */
private fun ByteBuffer.copy(): ByteArray = ByteArray(remaining()).also { val _ = duplicate().get(it) }
