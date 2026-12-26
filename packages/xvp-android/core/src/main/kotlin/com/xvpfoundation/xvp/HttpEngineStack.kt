package com.xvpfoundation.xvp

import android.content.Context
import android.net.http.ConnectionMigrationOptions
import android.net.http.HttpEngine
import android.net.http.HttpException
import android.net.http.UploadDataProvider
import android.net.http.UploadDataSink
import android.net.http.UrlRequest
import android.net.http.UrlResponseInfo
import android.os.Build
import android.os.Process
import androidx.annotation.RequiresExtension
import androidx.annotation.VisibleForTesting
import java.io.File
import java.io.IOException
import java.net.CookieHandler
import java.net.SocketTimeoutException
import java.net.URI
import java.net.URISyntaxException
import java.nio.ByteBuffer
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.time.Duration
import kotlin.time.TimeMark
import kotlin.time.TimeSource
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.Channel

/**
 * The HTTP stack of newer devices, with HTTP/2 and HTTP/3. No thread waits for an answer here. See [mayUseHttpEngine]
 * before you make one.
 *
 * @param memory a folder for what it knows of servers, so that the next start of the app connects sooner. Null if it
 *   should not remember any
 */
@RequiresExtension(extension = Build.VERSION_CODES.S, version = 7)
internal class HttpEngineStack(context: Context, memory: File?) : HttpStack {

    /** It has threads, connections and a memory of servers, so one has to do for the whole process. */
    private val engine = engine(context, memory)

    override suspend fun send(request: MediaRequest, sink: MediaSink, from: String?): Redirect? =
        Exchange(request.patience).use { exchange(request, sink, from, it) }

    private suspend fun exchange(request: MediaRequest, sink: MediaSink, from: String?, exchange: Exchange): Redirect? {
        val call = call(request, exchange)
        call.start()
        try {
            val answer = exchange.answer()
            if (!request.isAnonymous) cookies(request.uri) { put(it, answer.info.headers.asMap) }
            val status = answer.info.httpStatusCode
            if (answer.target != null && status in Redirect.STATUS) return Redirect(status, answer.target)
            sink.respond(status, unpackedHeaders(answer.info.headers.asMap), from)
            exchange.sink = sink as? EagerSink
            while (true) {
                val piece = exchange.next(call) ?: return null
                sink.write(piece)
            }
        } catch (error: HttpException) {
            val message = error.message.orEmpty()
            when {
                // This will be the same next time.
                "ERR_CERT_" in message -> throw XvpException.Network(cause = error)
                // Browsers keep off the ports of other services. A server at home does not know that.
                "ERR_UNSAFE_PORT" in message -> return UrlConnectionStack.send(request, sink, from)
                else -> throw error
            }
        } finally {
            call.cancel() // does nothing if it is over
        }
    }

    private fun call(request: MediaRequest, exchange: Exchange): UrlRequest {
        val builder =
            engine
                .newUrlRequestBuilder(request.uri, DIRECTLY, exchange)
                .setDirectExecutorAllowed(true)
                .setTrafficStatsTag(TRAFFIC_TAG)
                .setPriority(
                    when (request.purpose) {
                        RequestPurpose.Manifest,
                        RequestPurpose.Key -> UrlRequest.REQUEST_PRIORITY_HIGHEST
                        RequestPurpose.Thumbnail,
                        RequestPurpose.Artwork -> UrlRequest.REQUEST_PRIORITY_LOWEST
                        else -> UrlRequest.REQUEST_PRIORITY_MEDIUM
                    }
                )
        // The stack decides this itself: `identity` for a range, and else whatever it can unpack.
        val headers = request.allHeaders() - "Accept-Encoding"
        headers.forEach(builder::addHeader)
        if (!request.isAnonymous) {
            cookies(request.uri) { get(it, headers.mapValues { (_, value) -> listOf(value) }) }?.forEach { (name, values) ->
                if (values.isNotEmpty()) builder.addHeader(name, values.joinToString("; "))
            }
        }
        if (request.isHeadOnly) builder.setHttpMethod("HEAD")
        request.body?.let { builder.setHttpMethod("POST").setUploadDataProvider(Upload(it), DIRECTLY) }
        return builder.build()
    }

    /** The stack knows no cookies. `HttpURLConnection` asks this one, which an app can set. */
    @IgnorableReturnValue
    private fun <T> cookies(uri: String, ask: CookieHandler.(URI) -> T): T? =
        try {
            CookieHandler.getDefault()?.ask(URI(uri))
        } catch (_: URISyntaxException) {
            null // such an address has no cookies
        }

    /** Writes down what it remembers, and ends. An app has one for all of its life, so only tests need this. */
    @VisibleForTesting fun close(): Unit = engine.shutdown()

    private companion object {
        /** On the thread of the stack. Whatever runs there must not wait. */
        val DIRECTLY = Executor(Runnable::run)

        /** More than enough for what there is to know of servers. */
        const val MEMORY = 1L shl 20

        fun engine(context: Context, memory: File?): HttpEngine {
            if (memory != null) {
                try {
                    val _ = memory.mkdirs()
                    return builder(context)
                        .setStoragePath(memory.path)
                        // Which servers there are and what they can do, but nothing that they have sent.
                        .setEnableHttpCache(HttpEngine.Builder.HTTP_CACHE_DISK_NO_HTTP, MEMORY)
                        .build()
                } catch (error: RuntimeException) {
                    // There is no room, or another one has the folder already.
                    logWarning("The network does not remember servers", error)
                }
            }
            return builder(context).build()
        }

        fun builder(context: Context): HttpEngine.Builder =
            HttpEngine.Builder(context)
                .setConnectionMigrationOptions(
                    ConnectionMigrationOptions.Builder()
                        // A download with HTTP/3 goes on when the phone leaves its Wi-Fi.
                        .setDefaultNetworkMigration(ConnectionMigrationOptions.MIGRATION_OPTION_ENABLED)
                        .build()
                )
    }
}

/**
 * What the stack says about one request. It says so on its own thread, and a coroutine takes it from here.
 *
 * @property patience how long the server may say nothing
 */
@RequiresExtension(extension = Build.VERSION_CODES.S, version = 7)
private class Exchange(private val patience: Duration) : UrlRequest.Callback, AutoCloseable {

    /** @property target where the server wants the request to go */
    class Answer(val info: UrlResponseInfo, val target: String?)

    private val answer = CompletableDeferred<Answer>()

    /** Never has more than one, because the next one is asked for after it. */
    private val pieces = Channel<ByteBuffer>(1)
    private val buffer = Buffers.take()
    private val isAlone = AtomicBoolean()

    /** Takes pieces before a coroutine hears of them. */
    @Volatile var sink: EagerSink? = null

    /** Since when somebody waits for the server. Null while it is the player that takes its time. */
    @Volatile private var since: TimeMark? = TimeSource.Monotonic.markNow()

    @Volatile private var isOpen = true

    private val watch = Runnable(::look)

    init {
        look()
    }

    /**
     * Ends the wait for a server that says nothing any more. It looks only when that can be so. A timeout for each piece
     * would wake up the thread that waits for them each time, and coroutines would keep a thread only for this.
     */
    private fun look() {
        if (!isOpen) return
        val rest = patience - (since?.elapsedNow() ?: Duration.ZERO)
        if (rest > Duration.ZERO) {
            // Rounded up, since looking too early means to look again.
            val _ = deviceHandler.postDelayed(watch, rest.inWholeMilliseconds + 1)
            return
        }
        val error = SocketTimeoutException("Nothing came for $patience")
        val _ = answer.completeExceptionally(error)
        val _ = pieces.close(error)
    }

    suspend fun answer(): Answer = answer.await().also { since = null }

    /** The next bytes that [sink] has not taken, which stay until the next call. Null at the end. */
    suspend fun next(call: UrlRequest): ByteBuffer? {
        read(call)
        val result = pieces.receiveCatching()
        since = null
        result.exceptionOrNull()?.let { throw it }
        return result.getOrNull()
    }

    private fun read(call: UrlRequest) {
        buffer.window(0, buffer.capacity())
        since = TimeSource.Monotonic.markNow()
        call.read(buffer)
    }

    /** Nobody waits any more. */
    override fun close() {
        isOpen = false
        deviceHandler.removeCallbacks(watch)
        letGo()
    }

    /** Until its last word, the stack can write into the buffer. So the last one of the two gives it back. */
    private fun letGo() {
        if (!isAlone.compareAndSet(false, true)) Buffers.give(buffer)
    }

    override fun onRedirectReceived(request: UrlRequest, info: UrlResponseInfo, newLocationUrl: String) {
        val _ = answer.complete(Answer(info, newLocationUrl))
    }

    override fun onResponseStarted(request: UrlRequest, info: UrlResponseInfo) {
        // The stack puts its thread behind everything else on the device. Then a film that keeps the processor busy
        // would get no more bytes.
        if (Process.getThreadPriority(0) > Process.THREAD_PRIORITY_DEFAULT) {
            Process.setThreadPriority(Process.THREAD_PRIORITY_DEFAULT)
        }
        val _ = answer.complete(Answer(info, null))
    }

    override fun onReadCompleted(request: UrlRequest, info: UrlResponseInfo, byteBuffer: ByteBuffer) {
        byteBuffer.window(0, byteBuffer.position())
        if (sink?.offer(byteBuffer) == true) return read(request)
        val _ = pieces.trySend(byteBuffer)
    }

    override fun onSucceeded(request: UrlRequest, info: UrlResponseInfo) = end(null)

    override fun onFailed(request: UrlRequest, info: UrlResponseInfo?, error: HttpException) = end(error)

    override fun onCanceled(request: UrlRequest, info: UrlResponseInfo?) = end(null)

    private fun end(error: HttpException?) {
        val _ = answer.completeExceptionally(error ?: IOException("The request has no answer"))
        val _ = pieces.close(error)
        letGo()
    }
}

/** Sends the body of a request. */
@RequiresExtension(extension = Build.VERSION_CODES.S, version = 7)
private class Upload(private val body: ByteArray) : UploadDataProvider() {
    private var at = 0

    override fun getLength(): Long = body.size.toLong()

    override fun read(sink: UploadDataSink, buffer: ByteBuffer) {
        val count = minOf(buffer.remaining(), body.size - at)
        buffer.put(body, at, count)
        at += count
        sink.onReadSucceeded(false)
    }

    override fun rewind(sink: UploadDataSink) {
        at = 0
        sink.onRewindSucceeded()
    }
}
