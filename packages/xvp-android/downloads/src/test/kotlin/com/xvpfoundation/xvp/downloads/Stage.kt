@file:OptIn(InternalXvpApi::class, ExperimentalCoroutinesApi::class)

package com.xvpfoundation.xvp.downloads

import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.MediaRequest
import com.xvpfoundation.xvp.MediaSink
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest

/** A device with downloads, whose time is that of the test. */
internal class Stage(private val scope: TestScope) {
    val server = Server()
    val network = MutableStateFlow(Connection(isOnline = true))
    var free: () -> Long = { Long.MAX_VALUE }

    /** What Android was asked to do. */
    val carried = CopyOnWriteArrayList<Set<Boolean>>()

    val directory: File = Files.createTempDirectory("downloads").toFile()

    /** Begins with what the disk has, as after the start of a process. */
    fun open(directory: File = this.directory): Downloads {
        val dispatcher = StandardTestDispatcher(scope.testScheduler)
        val downloads =
            Downloads(
                directory,
                server,
                FakePlanner(),
                network,
                dispatcher,
                scope.testScheduler.timeSource,
                free = { free() },
                carrier = { Carrier(carried::add) },
            )
        scope.runCurrent()
        return downloads
    }
}

internal fun stage(test: suspend TestScope.(Stage) -> Unit) = runTest {
    val stage = Stage(this)
    try {
        test(stage)
    } finally {
        stage.directory.deleteRecursively()
    }
}

/** Has files, and answers as one on the internet does. */
internal class Server : MediaLoader {
    /** By their address, without what is behind a question mark. */
    val files = HashMap<String, ByteArray>()
    val requests = CopyOnWriteArrayList<MediaRequest>()

    /** Runs before each piece of an answer. */
    var onWrite: suspend (MediaRequest) -> Unit = {}

    /** Changes an answer: the status and the headers. */
    var change: (MediaRequest, Int, Map<String, String>) -> Pair<Int, Map<String, String>> = { _, status, headers ->
        status to headers
    }

    override suspend fun load(request: MediaRequest, sink: MediaSink) {
        requests += request
        val bytes = files[pathOf(request.uri)]
        if (bytes == null) return sink.respond(404)
        val part = request.range?.let { it.first.toInt()..minOf(it.last, bytes.size - 1L).toInt() } ?: bytes.indices
        val length = "Content-Length" to "${part.count()}"
        val (status, headers) =
            if (request.range == null) change(request, 200, mapOf(length))
            else change(request, 206, mapOf(length, "Content-Range" to "bytes ${part.first}-${part.last}/${bytes.size}"))
        sink.respond(status, headers)
        for (begin in part step PIECE) {
            onWrite(request)
            sink.write(ByteBuffer.wrap(bytes, begin, minOf(PIECE, part.last + 1 - begin)))
        }
    }

    private companion object {
        const val PIECE = 400
    }
}

/** Nobody can reach a server any more. */
internal fun Server.goAway() {
    change = { _, _, _ -> throw IOException("No network") }
}

internal fun film(size: Int = 5500): ByteArray = ByteArray(size) { (it * 31 + it / 256).toByte() }
