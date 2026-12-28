package com.xvpfoundation.xvp

import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer

/** Something small in one piece, such as a poster, a list of channels or subtitles. */
internal class SmallFile(val status: Int, val headers: Map<String, String>, val uri: String, val bytes: ByteArray)

/** Loads all of it, from this device or from elsewhere. If the address leads to a film by mistake, it throws. */
internal suspend fun MediaLoader.loadAll(request: MediaRequest, files: LocalFiles): SmallFile =
    loadInto(MemorySink(), request, files)

/**
 * The same for a text. Null if the address leads to something else, of which it loads only the beginning.
 *
 * @param most so many bytes are no text of this kind any more
 */
internal suspend fun MediaLoader.loadText(request: MediaRequest, files: LocalFiles, most: Int = MOST): SmallFile? {
    val sink = MemorySink(most, isForText = true)
    return try {
        loadInto(sink, request, files)
    } catch (error: Exception) {
        if (sink.isFull) null else throw error
    }
}

private suspend fun MediaLoader.loadInto(sink: MemorySink, request: MediaRequest, files: LocalFiles): SmallFile {
    if (LocalFiles.isLocal(request.uri)) files.load(request, sink) else load(request, sink)
    return SmallFile(sink.status, sink.headers, sink.uri ?: request.uri, sink.bytes.toByteArray())
}

@OptIn(InternalXvpApi::class)
private class MemorySink(private val most: Int = MOST, private val isForText: Boolean = false) : MediaSink {
    val bytes = ByteArrayOutputStream()
    private val beginning = Beginning()

    /** Whether it has refused to take more. */
    var isFull = false
        private set

    var status = 0
        private set

    var headers = emptyMap<String, String>()
        private set

    var uri: String? = null
        private set

    override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) {
        this.status = status
        this.headers = headers
        this.uri = uri
    }

    override suspend fun write(bytes: ByteBuffer) {
        val piece = ByteArray(bytes.remaining())
        val _ = bytes.get(piece)
        isFull = this.bytes.size() + piece.size > most || isForText && beginning.isBinary(piece)
        if (isFull) throw XvpException.Damaged("It has more than ${most shr 20} MiB, or it is no text")
        this.bytes.write(piece)
    }
}

/** A Blu-ray file goes straight to Rust. Only text needs to stay here until we know its alphabet. */
@OptIn(InternalXvpApi::class)
internal class SubtitleSink(private val target: MediaSink, private val language: String?) : MediaSink {
    // Rust accepts 2 MiB of UTF-8. A file in UTF-16 can take twice that.
    private val text = MemorySink(4 shl 20, isForText = true)
    // PG, two times and a segment type. A text can also start with the letters PG.
    private val mark = ByteBuffer.allocate(11)
    private var output: MediaSink = text
    private var room = MOST

    override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) {
        target.respond(status, headers - "Content-Length", uri)
    }

    override suspend fun write(bytes: ByteBuffer) {
        if (bytes.remaining() > room) throw XvpException.Damaged("The subtitle file exceeds 32 MiB")
        room -= bytes.remaining()
        if (mark.hasRemaining()) {
            while (mark.hasRemaining() && bytes.hasRemaining()) mark.put(bytes.get())
            if (mark.hasRemaining()) return
            val pg = mark.get(0) == 'P'.code.toByte() && mark.get(1) == 'G'.code.toByte()
            if (pg && (mark.get(10) == 0x16.toByte() || (2..9).any { mark.get(it) == 0.toByte() })) output = target
            output.write(ByteBuffer.wrap(mark.array()))
        }
        if (bytes.hasRemaining()) output.write(bytes)
    }

    suspend fun finish() {
        if (output === target) return
        if (mark.hasRemaining()) text.write(ByteBuffer.wrap(mark.array(), 0, mark.position()))
        target.write(ByteBuffer.wrap(unicode(text.bytes.toByteArray(), language)))
    }
}

private const val MOST = 32 shl 20

/** Tells a text from a film. No text has a zero, unless its first two bytes say that every letter has two of them. */
private class Beginning {
    private var size = 0
    private var mark = 0

    /** Whether something is a film that goes on with these bytes. It can arrive in pieces of any size. */
    fun isBinary(piece: ByteArray): Boolean {
        for (at in 0 until minOf(piece.size, MOST_TO_LOOK_AT - size)) {
            size++
            if (size <= 2) mark = mark shl 8 or piece[at].toUByte().toInt()
            if (piece[at] == 0.toByte() && !(size > 2 && (mark == 0xfffe || mark == 0xfeff))) return true
        }
        return false
    }

    private companion object {
        const val MOST_TO_LOOK_AT = 64 shl 10
    }
}
