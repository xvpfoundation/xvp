package com.xvpfoundation.xvp

import java.util.concurrent.ConcurrentHashMap
import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** See [withBytes]. */
internal class BytesLoader(
    val loader: MediaLoader,
    private val scheme: String,
    private val open: suspend (uri: String) -> ByteSource,
) : MediaLoader {

    override suspend fun load(request: MediaRequest, sink: MediaSink) {
        if (!request.uri.startsWith("$scheme:", ignoreCase = true)) return loader.load(request, sink)
        // The engine closes them after the last request for an item. Without it there is only this request.
        val shared = currentCoroutineContext()[SharedSources]
        if (shared != null) shared.answer(request, sink, open) else SharedSources().use { it.answer(request, sink, open) }
    }
}

/**
 * What loaders have opened for one item, see [withBytes] and [sharedByItem]. It is in the context of each load for the
 * item, and whoever has put it there closes it after the last one.
 */
internal class SharedSources : AbstractCoroutineContextElement(SharedSources), AutoCloseable {

    private class Shared(val source: ByteSource) {
        /** An app does not expect two calls at once. */
        val turn = Mutex()
    }

    private val opening = Mutex()
    private val sources = HashMap<Pair<Any, String>, Shared>()

    /** By the loader. */
    val others = ConcurrentHashMap<MediaLoader, AutoCloseable>()

    suspend fun answer(request: MediaRequest, sink: MediaSink, open: suspend (uri: String) -> ByteSource) {
        val key = open to request.uri
        val shared =
            opening.withLock {
                // Without a size there is no way back, so each request gets one of its own.
                sources[key] ?: Shared(open(request.uri)).also { if (it.source.size != null) sources[key] = it }
            }
        if (shared.source.size != null) {
            shared.source.answer(request, sink, shared.turn)
        } else {
            shared.source.use { it.answer(request, sink, shared.turn) }
        }
    }

    override fun close() {
        for (shared in sources.values) {
            try {
                shared.source.close()
            } catch (error: Exception) {
                logWarning("The app cannot close its bytes", error)
            }
        }
        others.values.forEach(AutoCloseable::close)
    }

    companion object Key : CoroutineContext.Key<SharedSources>
}

/**
 * What this loader keeps for the item whose load is running. The first one makes it, and it is closed after the last one.
 * Null if the load belongs to no item, such as that of a poster.
 */
@InternalXvpApi
public suspend fun <T : AutoCloseable> MediaLoader.sharedByItem(make: () -> T): T? {
    val shared = currentCoroutineContext()[SharedSources] ?: return null
    @Suppress("UNCHECKED_CAST") // each loader has only one
    return shared.others.computeIfAbsent(this) { make() } as T
}

/** All loads in [block] are those of one item, as if a player had it open until the end. For the tests of a loader. */
@InternalXvpApi
public suspend fun <T> asOneItem(block: suspend () -> T): T =
    SharedSources().use { withContext(it) { block() } }

/** Answers as a server would, with all of it or with a part. */
internal suspend fun ByteSource.answer(request: MediaRequest, sink: MediaSink, turn: Mutex = Mutex()) {
    val size = size
    val range = request.range
    val wanted =
        when {
            size == null -> 0..<Long.MAX_VALUE
            range == null -> 0..<size
            else -> range.first..minOf(range.last, size - 1)
        }
    when {
        size == null -> sink.respond(200)
        range == null -> sink.respond(200, mapOf("Content-Length" to "$size"))
        wanted.isEmpty() -> return sink.respond(416, mapOf("Content-Range" to "bytes */$size"))
        else -> {
            val length = wanted.last - wanted.first + 1
            val place = "bytes ${wanted.first}-${wanted.last}/$size"
            sink.respond(206, mapOf("Content-Length" to "$length", "Content-Range" to place))
        }
    }
    if (request.isHeadOnly) return
    val buffer = Buffers.take()
    var at = wanted.first
    while (at <= wanted.last) {
        buffer.window(0, minOf(Buffers.SIZE.toLong(), wanted.last - at + 1).toInt())
        val count = turn.withLock { read(at, buffer) }
        check(count != 0) { "ByteSource.read has to wait until there is a byte" }
        if (count < 0) {
            check(size == null) { "The ByteSource is shorter than its size" }
            break
        }
        buffer.window(0, count)
        sink.write(buffer)
        at += count
    }
    // Not after an exception: the app could still write into it.
    Buffers.give(buffer)
}
