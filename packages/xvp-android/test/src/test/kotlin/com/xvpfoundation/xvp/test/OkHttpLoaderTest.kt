package com.xvpfoundation.xvp.test

import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.MediaRequest
import com.xvpfoundation.xvp.MediaSink
import java.nio.ByteBuffer
import kotlin.random.Random
import kotlin.test.Test
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okio.Buffer

// The README of the package shows this class, word for word.

class OkHttpLoader(private val client: OkHttpClient) : MediaLoader {
    override suspend fun load(request: MediaRequest, sink: MediaSink): Unit = coroutineScope {
        val call = client.newCall(request.toOkHttp())
        val watcher = launch(start = CoroutineStart.UNDISPATCHED) {
            try { awaitCancellation() } finally { call.cancel() }
        }
        call.execute().use { response ->
            sink.respond(response.code, response.headers.toMap(), response.request.url.toString())
            val buffer = ByteBuffer.allocate(64 * 1024)
            while (response.body.source().read(buffer) != -1) {
                buffer.flip()
                sink.write(buffer)
                buffer.clear()
            }
        }
        watcher.cancel()
    }

    private fun MediaRequest.toOkHttp(): Request {
        val builder = Request.Builder().url(uri)
        headers.forEach { (name, value) -> builder.header(name, value) }
        range?.let { builder.header("Range", "bytes=${it.first}-${it.last}") }
        if (isHeadOnly) builder.head()
        body?.let { builder.post(it.toRequestBody()) }
        return builder.build()
    }
}

class OkHttpLoaderTest {

    private val film = Random(0).nextBytes(300_000)

    /** Like any server of files: it sends the part that somebody asks for. */
    private val files =
        object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val range = request.headers["Range"]?.removePrefix("bytes=")?.split("-")
                val first = range?.first()?.toInt() ?: 0
                val last = minOf(range?.last()?.toLongOrNull() ?: Long.MAX_VALUE, film.size - 1L).toInt()
                val answer = MockResponse.Builder().code(if (range == null) 200 else 206)
                if (range != null) answer.addHeader("Content-Range", "bytes $first-$last/${film.size}")
                return answer.body(Buffer().write(film, first, last - first + 1)).build()
            }
        }

    @Test
    fun theHttpClientOfAnAppKeepsTheRules() = runTest {
        MockWebServer().use { server ->
            server.dispatcher = files
            server.start()
            checkMediaLoader(OkHttpLoader(OkHttpClient()), server.url("/film.mp4").toString(), film)
        }
    }
}
