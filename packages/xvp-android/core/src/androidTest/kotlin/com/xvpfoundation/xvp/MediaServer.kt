package com.xvpfoundation.xvp

import android.util.Log
import androidx.test.platform.app.InstrumentationRegistry
import java.io.FileNotFoundException
import java.net.InetAddress
import java.util.concurrent.CopyOnWriteArrayList
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import okio.Buffer

/** A web server with the media of the tests: the folder `stream`, and the clips that all platforms share. */
internal class MediaServer : AutoCloseable {

    private val assets = InstrumentationRegistry.getInstrumentation().context.assets
    private val server = MockWebServer()

    /** All that anybody asked for so far. */
    val requests = CopyOnWriteArrayList<RecordedRequest>()

    /** Answers in place of the usual one, which takes over for null. */
    @Volatile var trouble: (RecordedRequest) -> MockResponse? = { null }

    init {
        server.dispatcher =
            object : Dispatcher() {
                override fun dispatch(request: RecordedRequest): MockResponse {
                    requests += request
                    Log.i("XVPTest", "${request.method} ${request.name} ${request.headers["Range"].orEmpty()}")
                    return trouble(request) ?: answer(request)
                }
            }
        server.start(InetAddress.getByAddress(ByteArray(4)), port = 0) // it can be reached at all addresses of the device
    }

    fun at(path: String, host: String = "localhost"): String =
        server.url(path).newBuilder().host(host).build().toString()

    /** How often somebody asked for this file. */
    fun count(name: String): Int = requests.count { it.name == name }

    /**
     * The file, or the part of it that the request wants.
     *
     * @param hasRanges whether this server knows how to send a part
     */
    fun answer(request: RecordedRequest, hasRanges: Boolean = true): MockResponse {
        val path = request.url.encodedPath.removePrefix("/")
        val bytes =
            try {
                assets.open(path).use { it.readBytes() }
            } catch (_: FileNotFoundException) {
                return MockResponse(code = 404)
            }
        val range = request.headers["Range"]?.takeIf { hasRanges }?.removePrefix("bytes=")?.split("-")
        val first = range?.first()?.toInt() ?: 0
        val last = range?.last()?.toIntOrNull()?.coerceAtMost(bytes.lastIndex) ?: bytes.lastIndex
        val response =
            MockResponse.Builder()
                .addHeader("Content-Type", TYPES[path.substringAfterLast('.')] ?: "application/octet-stream")
                .addHeader("ETag", "\"${bytes.contentHashCode()}\"")
        if (range != null) {
            if (first > last) return MockResponse.Builder().code(416).addHeader("Content-Range", "bytes */${bytes.size}").build()
            response.code(206).addHeader("Content-Range", "bytes $first-$last/${bytes.size}")
        }
        return response.body(Buffer().write(bytes, first, last - first + 1)).build()
    }

    override fun close(): Unit = server.close()

    private companion object {
        val TYPES =
            mapOf(
                "m3u8" to "application/vnd.apple.mpegurl",
                "mpd" to "application/dash+xml",
                "mp4" to "video/mp4",
                "vtt" to "text/vtt",
                "jpg" to "image/jpeg",
            )
    }
}

internal val RecordedRequest.name: String
    get() = url.pathSegments.last()

/** The first byte that it wants. */
internal val RecordedRequest.first: Int
    get() = headers["Range"]?.substringAfter('=')?.substringBefore('-')?.toInt() ?: 0

/** Whether it wants something of the stream that plays after four seconds. */
internal val RecordedRequest.isForLater: Boolean
    get() =
        when (name) {
            "low.mp4" -> first >= 22_076
            "high.mp4" -> first >= 58_111
            "english.mp4" -> first >= 13_401
            else -> false
        }
