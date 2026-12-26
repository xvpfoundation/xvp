@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.downloads

import com.xvpfoundation.xvp.DownloadPlanner
import com.xvpfoundation.xvp.DownloadStep
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.MediaSink
import com.xvpfoundation.xvp.XvpException
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.ByteBuffer
import kotlinx.coroutines.CancellationException

/** How a load went. */
internal sealed interface End {
    class Read(val body: ByteArray, val uri: String?, val total: Long?) : End

    class Stored(val bytes: Long, val total: Long?) : End

    class Failed(val cause: Exception) : End

    class Refused(val status: Int, val headers: Map<String, String>) : End

    /** These are not the bytes that were asked for. */
    data object Damaged : End

    /** The disk does not take it, most likely because it is full. */
    class Broken(val error: XvpException) : End
}

/** The `ETag`, if two answers with the same one are from the same file. */
internal fun Map<String, String>.strongTag(): String? =
    entries.find { it.key.equals("etag", ignoreCase = true) }?.value?.takeIf { it.startsWith('"') }

/** Takes the answer to one [load], and says whether it is the right one. */
internal abstract class LoadSink(val load: DownloadStep.Load) : MediaSink, AutoCloseable {

    /** How many bytes are in a file that is not complete. */
    open val arriving: Long
        get() = 0

    /** How it ends, if that is clear before the last byte. */
    var verdict: End? = null
        private set

    /** The length of the whole file, if the server says it. */
    protected var total: Long? = null
        private set

    protected var uri: String? = null
        private set

    /** The `ETag` of the answer, if it is a strong one. Two parts with the same one are from the same file. */
    var version: String? = null
        private set

    private var hasAnswered = false

    /** How many bytes may still come. */
    private var room =
        load.range?.let { it.last - it.first + 1 }
            ?: if (load.isFile) Long.MAX_VALUE else DownloadPlanner.MOST_IN_MEMORY.toLong()

    override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) {
        check(!hasAnswered) { "A MediaLoader has called MediaSink.respond twice" }
        hasAnswered = true
        this.uri = uri
        val all = headers.mapKeys { (name, _) -> name.lowercase() }
        version = headers.strongTag()
        val range = load.range
        when {
            status !in 200..299 -> verdict = End.Refused(status, headers)
            status == 206 && range != null -> {
                // A loader for a file from elsewhere may leave this out. Then only the count of the bytes tells.
                val place = all["content-range"]?.let(PLACE::matchEntire) ?: return
                val (first, last, size) = place.destructured
                total = size.toLongOrNull()
                val isRight =
                    first.toLongOrNull() == range.first && (!load.isFile || last.toLongOrNull() == range.last)
                if (!isRight) verdict = End.Damaged
            }
            status != 200 -> verdict = End.Damaged
            // The beginning of everything is as good as a part.
            range != null -> if (load.isFile || range.first > 0) verdict = End.Damaged
            // The length of a packed answer is another one.
            "content-encoding" !in all -> total = all["content-length"]?.toLongOrNull()?.takeIf { it >= 0 }
        }
        if (verdict == End.Damaged) stop()
    }

    override suspend fun write(bytes: ByteBuffer) {
        check(hasAnswered) { "A MediaLoader has called MediaSink.write before MediaSink.respond" }
        if (verdict != null) {
            // What a server writes below an error. It is short, and the connection is good for another request then.
            val _ = bytes.position(bytes.limit())
            return
        }
        val isTooMuch = bytes.remaining() > room
        if (isTooMuch) {
            if (load.isFile) {
                verdict = End.Damaged
                stop()
            }
            val _ = bytes.limit(bytes.position() + room.toInt())
        }
        room -= bytes.remaining()
        try {
            take(bytes)
        } catch (error: IOException) {
            // The loader would think that this is the network.
            verdict = End.Broken(error.asXvpException())
            stop()
        }
        if (isTooMuch) {
            verdict = result()
            stop()
        }
    }

    /** Whoever calls this has said why in [verdict]. */
    private fun stop(): Nothing = throw CancellationException("Nobody needs the rest")

    /** The loader has returned. */
    fun end(): End {
        check(hasAnswered) { "MediaLoader.load has returned without a call of MediaSink.respond" }
        return verdict
            ?: if (load.isFile && load.range != null && room > 0) End.Damaged
            else
                try {
                    result()
                } catch (error: IOException) {
                    End.Broken(error.asXvpException())
                }
    }

    protected abstract fun take(bytes: ByteBuffer)

    protected abstract fun result(): End

    private companion object {
        val PLACE = Regex("""\s*bytes\s+(\d+)-(\d+)/(\d+|\*)\s*""", RegexOption.IGNORE_CASE)
    }
}

/** For what Rust wants to read. */
internal class MemorySink(load: DownloadStep.Load) : LoadSink(load) {
    private val body = ByteArrayOutputStream()

    override fun take(bytes: ByteBuffer) {
        val piece = ByteArray(bytes.remaining())
        val _ = bytes.get(piece)
        body.write(piece)
    }

    override fun result() = End.Read(body.toByteArray(), uri, total)

    override fun close() = Unit
}

/** For what belongs into [file]. */
internal class FileSink(load: DownloadStep.Load, private val file: File) : LoadSink(load) {
    private val unfinished = file.unfinished()
    private var stream: FileOutputStream? = null

    @Volatile
    override var arriving = 0L
        private set

    override fun take(bytes: ByteBuffer) {
        val channel = open().channel
        while (bytes.hasRemaining()) arriving += channel.write(bytes)
    }

    private fun open(): FileOutputStream =
        stream
            ?: run {
                file.parentFile?.mkdirs()
                FileOutputStream(unfinished).also { stream = it }
            }

    override fun result(): End {
        val stream = open()
        stream.fd.sync()
        stream.close()
        unfinished.finish(file)
        return End.Stored(arriving, total)
    }

    override fun close() {
        try {
            stream?.close()
        } catch (error: IOException) {
            logWarning("A file cannot be closed", error)
        }
        unfinished.delete() // the next try begins it anew, and a full disk needs the room
    }
}
