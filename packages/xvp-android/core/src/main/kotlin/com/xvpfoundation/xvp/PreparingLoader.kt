package com.xvpfoundation.xvp

import java.nio.ByteBuffer
import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** See [preparing]. */
internal class PreparingLoader(
    val loader: MediaLoader,
    private val prepare: suspend (MediaRequest) -> MediaRequest,
) : MediaLoader {

    /** Only one request at a time asks the app for something new. */
    private val renewal = Mutex()

    /** How often the app has brought something new. */
    @Volatile private var renewals = 0

    override suspend fun load(request: MediaRequest, sink: MediaSink) {
        val before = renewals
        val first = prepare(request)
        val doubtful = DoubtfulSink(sink)
        send(first, doubtful)
        val refusal = doubtful.refusal ?: return
        val second =
            renewal.withLock {
                if (renewals != before) prepare(request)
                else prepare(request.copy(wasRefused = true)).also { renewals = before + 1 }
            }
        if (second.copy(wasRefused = first.wasRefused) == first) {
            // The app has nothing better, so the server would say the same again.
            sink.respond(refusal.status, refusal.headers, refusal.uri)
        } else {
            send(second, sink)
        }
    }

    private suspend fun send(request: MediaRequest, sink: MediaSink) {
        val outer = currentCoroutineContext()[Redirects]
        withContext(Redirects { prepare(outer?.prepare(it) ?: it) }) { loader.load(request, sink) }
    }
}

/** What to do with a request that goes on to another server. [MediaLoader.System] finds it in its context. */
internal class Redirects(val prepare: suspend (MediaRequest) -> MediaRequest) :
    AbstractCoroutineContextElement(Redirects) {
    companion object Key : CoroutineContext.Key<Redirects>
}

/** Keeps a refusal to itself, because the next try can bring a better answer. */
@OptIn(InternalXvpApi::class)
private class DoubtfulSink(private val sink: MediaSink) : MediaSink {

    class Refusal(val status: Int, val headers: Map<String, String>, val uri: String?)

    var refusal: Refusal? = null
        private set

    override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) {
        if (status == 401 || status == 403) refusal = Refusal(status, headers, uri) else sink.respond(status, headers, uri)
    }

    override suspend fun write(bytes: ByteBuffer) {
        if (refusal == null) sink.write(bytes) else bytes.skip()
    }
}
