@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.downloads

import com.xvpfoundation.xvp.DownloadCopy
import com.xvpfoundation.xvp.DownloadPlanner
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.MediaRequest
import com.xvpfoundation.xvp.MediaSink
import com.xvpfoundation.xvp.NEARBY
import com.xvpfoundation.xvp.RequestPurpose
import com.xvpfoundation.xvp.sharedByItem
import java.io.File
import java.io.FileInputStream
import java.io.FileNotFoundException
import java.nio.ByteBuffer
import java.util.Optional
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first

/** Answers as a server would, with what is on the disk. Everything else goes [upstream]. */
internal class StoredLoader(
    private val planner: DownloadPlanner,
    private val upstream: MediaLoader,
    private val entries: StateFlow<List<Entry>?>,
    private val folderOf: (Entry) -> Folder,
    private val lose: (Entry) -> Unit,
    /** Is called when nobody reads a [removed][remove] download any more. */
    private val clear: (Entry) -> Unit,
) : MediaLoader {

    /** By the name of the folder. A long stream has a long list of files, so it is read only once. */
    private val copies = HashMap<String, Copy>()

    /** A complete download, and how many read it. */
    private class Copy(val entry: Entry, val files: DownloadCopy) {
        var readers = 0
        var isRemoved = false
    }

    /**
     * Where one item of a player gets its media. It stays with where it has begun: a stream has other addresses on the
     * disk than at its server, and what is removed is still needed until the item is closed.
     */
    private inner class Reader : AutoCloseable {
        var copy: Copy? = null
        var isAtServer = false

        /** The strong `ETag` that the server gave a film at first, or null, by its path. */
        val versions = ConcurrentHashMap<String, Optional<String>>()

        override fun close() = leave(this)
    }

    /** Some bytes on the disk. */
    private class Piece(val file: File, val range: LongRange)

    private class Stored(val entry: Entry, val total: Long, val pieces: List<Piece>, val version: String? = null)

    override suspend fun load(request: MediaRequest, sink: MediaSink) {
        val reader = sharedByItem { Reader() }
        if (reader != null) load(request, sink, reader) else Reader().use { load(request, sink, it) }
    }

    private suspend fun load(request: MediaRequest, sink: MediaSink, reader: Reader) {
        // The list has to be there, or a player would ask the network for what is on the disk.
        val _ = entries.first { it != null }
        val stored = if (request.body == null) find(request, reader) else null
        if (stored == null) return fetch(request, sink, reader)
        val first =
            try {
                stored.pieces.firstOrNull()?.let { FileInputStream(it.file) }
            } catch (_: FileNotFoundException) {
                forget(stored.entry, reader)
                return fetch(request, sink, reader)
            }
        try {
            first.use { stored.answer(request, sink, first) }
        } catch (error: FileNotFoundException) {
            // The player takes this for a lost connection, and goes on at the server.
            forget(stored.entry, reader)
            throw error
        }
    }

    private suspend fun fetch(request: MediaRequest, sink: MediaSink, reader: Reader) =
        upstream.load(request, VersionSink(sink) { reader.versions.putIfAbsent(pathOf(request.uri), it) })

    /**
     * The download is not in the list any more. False if somebody still reads its files, and then [clear] tells when they
     * can go.
     */
    @Synchronized
    fun remove(entry: Entry): Boolean {
        val copy = copies.remove(entry.folder) ?: return true
        copy.isRemoved = true
        if (copy.readers == 0) copy.files.close()
        return copy.readers == 0
    }

    /** Files are gone, so this copy is of no use any more. */
    @Synchronized
    private fun forget(entry: Entry, reader: Reader) {
        lose(entry)
        val copy = copies.remove(entry.folder)
        if (copy?.readers == 0) copy.files.close()
        leave(reader)
        reader.isAtServer = true
    }

    @Synchronized
    private fun leave(reader: Reader) {
        val copy = reader.copy ?: return
        reader.copy = null
        if (--copy.readers > 0 || copies[copy.entry.folder] === copy) return
        copy.files.close()
        if (copy.isRemoved) clear(copy.entry)
    }

    @Synchronized
    private fun find(request: MediaRequest, reader: Reader): Stored? {
        val path = pathOf(request.uri)
        val entry = entryFor(request, reader)
        if (entry == null) {
            reader.isAtServer = true
            return null
        }
        val folder = folderOf(entry)
        extra(entry, folder, request)?.let { return it }
        val isMedia = path == pathOf(entry.media.uri) || path == pathOf(entry.source)
        // Thumbnails, the index and the subtitles inside of a film are parts of it as well.
        val isFilm = isMedia && request.purpose != RequestPurpose.Manifest
        val version = entry.version?.takeIf { isFilm && it.isNotEmpty() }
        if (reader.isAtServer) {
            // The engine goes on with a film from elsewhere if that has the version it began with, or if it had none.
            val begun = reader.versions[path] ?: return null
            if (!isFilm || begun.orElse(version) != version) return null
        }
        val copy = reader.copy ?: copyOf(entry, folder) ?: return null
        // The disk knows the media by its first address.
        val uri = if (path == pathOf(entry.media.uri)) entry.source else request.uri
        val file = copy.files.find(uri, request.range)
        if (file == null) {
            if (reader.copy == null) reader.isAtServer = true
            return null
        }
        if (reader.copy == null) {
            reader.copy = copy
            copy.readers++
        }
        return Stored(entry, file.total, file.parts.map { Piece(File(folder.files, it.name), it.range) }, version)
    }

    private fun entryFor(request: MediaRequest, reader: Reader): Entry? {
        val all = entries.value.orEmpty()
        reader.copy?.entry?.let { own -> return all.find { it.folder == own.folder } ?: own }
        val path = pathOf(request.uri)
        return all.find {
            it.isComplete &&
                if (request.mediaId != null) it.id == request.mediaId
                else path == pathOf(it.media.uri) || path == pathOf(it.source)
        }
    }

    /** Subtitles and the picture that the app has named. */
    private fun extra(entry: Entry, folder: Folder, request: MediaRequest): Stored? {
        val extras = entry.extras()
        val path = pathOf(request.uri)
        // With a new token, unless there is another one that differs only there.
        val extra = extras.find { it.uri == request.uri } ?: extras.singleOrNull { pathOf(it.uri) == path } ?: return null
        val file = File(folder.extras, extra.name)
        if (!file.exists()) return null
        val all = 0..<file.length()
        val wanted = request.range?.let { it.first..minOf(it.last, all.last) } ?: all
        return Stored(entry, file.length(), if (wanted.isEmpty()) emptyList() else listOf(Piece(file, wanted)))
    }

    private fun copyOf(entry: Entry, folder: Folder): Copy? {
        copies[entry.folder]?.let { return it }
        val files = folder.state()?.let(planner::finished)
        if (files == null) {
            lose(entry)
            return null
        }
        return Copy(entry, files).also { copies[entry.folder] = it }
    }

    private suspend fun Stored.answer(request: MediaRequest, player: MediaSink, first: FileInputStream?) {
        val sink = NearbySink(player)
        val count = pieces.sumOf { it.range.last - it.range.first + 1 }
        val range = request.range
        val tag = if (version == null) emptyMap() else mapOf("ETag" to version)
        when {
            range == null -> sink.respond(200, mapOf("Content-Length" to "$count") + tag)
            count == 0L -> return sink.respond(416, mapOf("Content-Range" to "bytes */$total"))
            else -> {
                val place = "bytes ${range.first}-${range.first + count - 1}/$total"
                sink.respond(206, mapOf("Content-Length" to "$count", "Content-Range" to place) + tag)
            }
        }
        if (request.isHeadOnly) return
        val buffer = ByteBuffer.allocate(64 * 1024)
        for ((index, piece) in pieces.withIndex()) {
            val stream = if (index == 0 && first != null) first else FileInputStream(piece.file)
            stream.use { it.copyTo(sink, piece.range, buffer) }
        }
    }

    private suspend fun FileInputStream.copyTo(sink: MediaSink, range: LongRange, buffer: ByteBuffer) {
        val _ = channel.position(range.first)
        var left = range.last - range.first + 1
        while (left > 0) {
            currentCoroutineContext().ensureActive()
            val size = read(buffer.array(), 0, minOf(left, buffer.capacity().toLong()).toInt())
            if (size < 0) throw FileNotFoundException("A file is shorter than it was")
            buffer.clear().limit(size)
            sink.write(buffer)
            left -= size
        }
    }
}

/** Tells the [strongTag] of a good answer. */
private class VersionSink(private val sink: MediaSink, private val tell: (Optional<String>) -> Unit) :
    MediaSink by sink {

    override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) {
        if (status in 200..299) tell(Optional.ofNullable(headers.strongTag()))
        sink.respond(status, headers, uri)
    }
}

/** Says of every answer that it is [NEARBY]. */
private class NearbySink(private val sink: MediaSink) : MediaSink by sink {

    override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) =
        sink.respond(status, headers + (NEARBY to "yes"), uri)
}
