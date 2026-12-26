package com.xvpfoundation.xvp

import android.net.TrafficStats
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.nio.ByteBuffer
import java.security.cert.CertificateException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.zip.GZIPInputStream
import javax.net.ssl.SSLPeerUnverifiedException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

/** What every Android has: HTTP/1.1, with a thread that waits for each request. */
internal object UrlConnectionStack : HttpStack {

    override suspend fun send(request: MediaRequest, sink: MediaSink, from: String?): Redirect? {
        val connection = URL(request.uri).openConnection() as HttpURLConnection
        return stoppable(connection::disconnect) {
            val status = connection.ask(request)
            val target = connection.getHeaderField("Location")
            if (status in Redirect.STATUS && target != null) {
                connection.inputStream.close() // so that the connection can be used again
                return@stoppable Redirect(status, URL(connection.url, target).toString())
            }
            val isPacked = connection.contentEncoding.equals("gzip", ignoreCase = true)
            sink.respond(status, unpackedHeaders(connection.headerFields), from)
            val stream = if (status < 400) connection.inputStream else connection.errorStream
            // Some servers pack what they send even if nobody has asked for it.
            (if (isPacked && !request.isHeadOnly) GZIPInputStream(stream) else stream)?.use {
                val bytes = ByteArray(Buffers.SIZE)
                while (true) {
                    val count = it.read(bytes)
                    if (count < 0) break
                    sink.write(ByteBuffer.wrap(bytes, 0, count))
                }
            }
            null
        }
    }

    /** Sends the request, and returns the status. */
    private fun HttpURLConnection.ask(request: MediaRequest): Int {
        instanceFollowRedirects = false
        useCaches = !request.skipsCache
        connectTimeout = request.patience.inWholeMilliseconds.coerceIn(1, Int.MAX_VALUE.toLong()).toInt()
        readTimeout = connectTimeout
        request.allHeaders().forEach(::setRequestProperty)
        if (request.isHeadOnly) requestMethod = "HEAD"
        TrafficStats.setThreadStatsTag(TRAFFIC_TAG)
        try {
            request.body?.let { body ->
                requestMethod = "POST"
                doOutput = true
                setFixedLengthStreamingMode(body.size)
                outputStream.use { it.write(body) }
            }
            return responseCode
        } catch (error: IOException) {
            val causes = generateSequence<Throwable>(error) { it.cause }
            val isNobodyWeTrust = error is SSLPeerUnverifiedException || causes.any { it is CertificateException }
            // This will be the same next time.
            throw if (isNobodyWeTrust) XvpException.Network(cause = error) else error
        } finally {
            TrafficStats.clearThreadStatsTag()
        }
    }
}

/** Every header once, and those left out that are no longer true after a stack has unpacked the body. */
internal fun unpackedHeaders(all: Map<String?, List<String>>): Map<String, String> = buildMap {
    // The first line of the answer has no name here, and is no header.
    for ((name, values) in all) if (name != null) put(name, values.joinToString())
    val packing = entries.firstOrNull { it.key.equals("Content-Encoding", ignoreCase = true) } ?: return@buildMap
    if (packing.value == "identity") return@buildMap
    keys.removeAll { it.equals("Content-Encoding", ignoreCase = true) || it.equals("Content-Length", ignoreCase = true) }
}

/** Runs [block], which waits on its thread. If nobody wants the result any more, [stop] makes it return. */
internal suspend fun <T> stoppable(stop: () -> Unit, block: suspend () -> T): T = coroutineScope {
    val isOver = AtomicBoolean()
    val guard =
        // Not on the dispatcher of the block, whose threads can all be waiting.
        launch(Dispatchers.IO, CoroutineStart.UNDISPATCHED) {
            try {
                awaitCancellation()
            } finally {
                if (!isOver.get()) stop()
            }
        }
    try {
        block()
    } finally {
        isOver.set(true)
        guard.cancel()
    }
}
