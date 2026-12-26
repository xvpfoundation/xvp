package com.xvpfoundation.xvp.ui

import android.content.Context
import android.content.res.AssetManager
import java.io.FileNotFoundException
import java.net.InetAddress
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import okio.Buffer

/** A web server on the device itself, with the clips of the project and a live stream. */
internal class FilmServer private constructor(private val assets: AssetManager) {

    /** How a server can be, too. */
    enum class Mood {
        Fine,

        /** It answers, but has a problem of its own. */
        Broken,

        /** Nobody hears from it. */
        Silent,
    }

    @Volatile var mood: Mood = Mood.Fine

    private val server = MockWebServer()
    private val start = TimeSource.Monotonic.markNow()

    /** Where its files are, such as `http://localhost:1234/`. */
    val address: String

    init {
        server.dispatcher =
            object : Dispatcher() {
                override fun dispatch(request: RecordedRequest): MockResponse = answer(request)
            }
        server.start(InetAddress.getByAddress("localhost", byteArrayOf(127, 0, 0, 1)), port = 0)
        address = "http://127.0.0.1:${server.port}/"
    }

    private fun answer(request: RecordedRequest): MockResponse {
        if (mood == Mood.Broken) return MockResponse(code = 503)
        if (mood == Mood.Silent) Thread.sleep(60_000)
        val path = request.url.encodedPath.removePrefix("/")
        val bytes =
            when (path) {
                "stream/live.m3u8" -> live().encodeToByteArray()
                else ->
                    try {
                        assets.open(path).use { it.readBytes() }
                    } catch (_: FileNotFoundException) {
                        return MockResponse(code = 404)
                    }
            }
        val range = request.headers["Range"]?.removePrefix("bytes=")?.split("-")
        val first = range?.first()?.toInt() ?: 0
        val last = range?.last()?.toIntOrNull()?.coerceAtMost(bytes.lastIndex) ?: bytes.lastIndex
        val response = MockResponse.Builder()
        if (range != null) {
            if (first > last) return MockResponse.Builder().code(416).build()
            response.code(206).addHeader("Content-Range", "bytes $first-$last/${bytes.size}")
        }
        return response.body(Buffer().write(bytes, first, last - first + 1)).build()
    }

    /** The last two minutes of a film that never ends, because it begins again every twelve seconds. */
    private fun live(): String = buildString {
        val first = (start.elapsedNow() / PART).toInt()
        appendLine("#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:2")
        appendLine("#EXT-X-MEDIA-SEQUENCE:$first")
        appendLine("#EXT-X-DISCONTINUITY-SEQUENCE:${(first + PARTS.size - 1) / PARTS.size}")
        for (number in first..<first + WINDOW) {
            if (number % PARTS.size == 0) appendLine("#EXT-X-DISCONTINUITY")
            if (number == first || number % PARTS.size == 0) appendLine(HEAD)
            appendLine("#EXTINF:2.0,\n#EXT-X-BYTERANGE:${PARTS[number % PARTS.size]}\nhigh.mp4")
        }
    }

    companion object {
        private var one: FilmServer? = null

        /** The one of this process, whoever has started it. */
        @Synchronized fun of(context: Context): FilmServer = one ?: FilmServer(context.assets).also { one = it }

        private val PART = 2.seconds
        private const val WINDOW = 60

        /** Length and beginning of each part of `high.mp4`, see `high.m3u8`. */
        private val PARTS =
            listOf("20508@836", "36758@21344", "22143@58102", "35034@80245", "23094@115279", "33623@138373")
        private const val HEAD = "#EXT-X-MAP:URI=\"high.mp4\",BYTERANGE=\"836@0\""
    }
}
