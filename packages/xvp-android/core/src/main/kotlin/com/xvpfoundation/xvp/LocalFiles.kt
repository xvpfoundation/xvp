package com.xvpfoundation.xvp

import android.content.ContentResolver
import android.content.Context
import android.content.res.AssetFileDescriptor
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.util.Base64
import java.io.File
import java.io.FileInputStream
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream
import java.nio.ByteBuffer
import java.nio.channels.Channels
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

/** Media on this device: files, what other apps share, and what is in the app itself. */
internal class LocalFiles(private val context: Context) {

    /**
     * Opens a file, so that Rust can read it without us. Null if it has no fixed size, because then somebody has to
     * [load] it.
     */
    suspend fun open(address: String): AssetFileDescriptor? = explained {
        val uri = Uri.parse(address)
        val file =
            when {
                uri.scheme == "data" -> null
                uri.isAsset ->
                    try {
                        context.assets.openFd(uri.assetPath)
                    } catch (_: FileNotFoundException) {
                        null // it is compressed, or it is not there
                    }
                uri.scheme == ContentResolver.SCHEME_FILE -> openFile(uri.path.orEmpty())
                uri.scheme == ContentResolver.SCHEME_CONTENT -> openContent(uri)
                else ->
                    try {
                        context.contentResolver.openAssetFileDescriptor(uri, "r")
                    } catch (_: FileNotFoundException) {
                        null // the same for a resource
                    }
            }
        file?.takeIf { it.isWhole } ?: null.also { file?.close() }
    }

    /** Reads whatever is there. Everything that goes wrong is an [XvpException] here. */
    suspend fun load(request: MediaRequest, sink: MediaSink): Unit = explained {
        source(request.uri).use { it.answer(request, sink) }
    }

    private suspend fun source(address: String): ByteSource {
        val uri = Uri.parse(address)
        if (uri.scheme == "data") return ByteSource(bytesOf(address))
        open(address)?.let { return FileSource(it) }
        if (uri.isAsset) {
            val stream = context.assets.open(uri.assetPath)
            return StreamSource(stream, stream.available().toLong())
        }
        val stream = context.contentResolver.openInputStream(uri) ?: throw FileNotFoundException("Nothing is there")
        val isInApp = uri.scheme == ContentResolver.SCHEME_ANDROID_RESOURCE
        return StreamSource(stream, stream.available().toLong().takeIf { isInApp })
    }

    /**
     * What somebody calls a file who sees it in a list, without its ending. Null for all that is no file, and if the app
     * that has it does not say.
     */
    suspend fun name(address: String): String? {
        val uri = Uri.parse(address)
        val name =
            when (uri.scheme) {
                ContentResolver.SCHEME_FILE -> uri.lastPathSegment
                ContentResolver.SCHEME_CONTENT ->
                    try {
                        explained { displayName(uri) }
                    } catch (error: XvpException) {
                        logDebug("There is no name for a file", error)
                        null
                    }
                else -> null
            }
        return name?.withoutEnding()?.ifBlank { null }
    }

    private suspend fun displayName(uri: Uri): String? {
        val signal = CancellationSignal()
        val columns = arrayOf(OpenableColumns.DISPLAY_NAME)
        return stoppable(signal::cancel) {
            context.contentResolver.query(uri, columns, null, null, null, signal)?.use {
                if (it.moveToFirst()) it.getString(0) else null
            }
        }
    }

    /**
     * Whether a playlist from [base] may name [address]. Otherwise one from the network, or one that somebody has put
     * into a public folder, could make the app read its own private files.
     */
    fun mayName(address: String, base: String): Boolean {
        val target = Uri.parse(address)
        val origin = Uri.parse(base)
        return when (target.scheme) {
            "data" -> true
            origin.scheme -> target.authority == origin.authority && (!target.isPrivate || origin.isPrivate)
            else -> false
        }
    }

    private val Uri.isPrivate: Boolean
        get() =
            scheme == ContentResolver.SCHEME_FILE &&
                !isAsset &&
                File(path.orEmpty()).canonicalFile.startsWith(context.dataDir.canonicalFile)

    private fun openFile(path: String): AssetFileDescriptor {
        val file =
            try {
                Os.open(path, OsConstants.O_RDONLY, 0) // the only one that says on every Android why it cannot
            } catch (error: ErrnoException) {
                throw IOException(error)
            }
        try {
            return AssetFileDescriptor(ParcelFileDescriptor.dup(file), 0, AssetFileDescriptor.UNKNOWN_LENGTH)
        } finally {
            Os.close(file)
        }
    }

    private suspend fun openContent(uri: Uri): AssetFileDescriptor? {
        val signal = CancellationSignal()
        // Without this Android 12 makes an older format out of a new film first, which takes as long as the film.
        val options =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                Bundle().apply { putBoolean(MediaStore.EXTRA_ACCEPT_ORIGINAL_MEDIA_FORMAT, true) }
            } else {
                null
            }
        var file: AssetFileDescriptor? = null
        try {
            stoppable(signal::cancel) {
                file = context.contentResolver.openTypedAssetFileDescriptor(uri, "*/*", options, signal)
            }
        } catch (error: CancellationException) {
            file?.close() // nobody waited for it any more
            throw error
        }
        return file
    }

    /** Says in words of the API why something cannot be read. */
    private suspend fun <T> explained(block: suspend () -> T): T =
        try {
            block()
        } catch (error: SecurityException) {
            throw XvpException.Blocked(AccessProblem.Permission, error)
        } catch (error: IOException) {
            val errno = (error.cause as? ErrnoException)?.errno
            val isForbidden = errno == OsConstants.EACCES || errno == OsConstants.EPERM
            throw if (isForbidden) XvpException.Blocked(AccessProblem.Permission, error) else XvpException.Storage(cause = error)
        } catch (error: RuntimeException) {
            // Another app can throw almost anything here. It also does if nobody waits for it any more.
            currentCoroutineContext().ensureActive()
            throw XvpException.Storage(cause = error)
        }

    companion object {
        private val SCHEMES =
            setOf(
                ContentResolver.SCHEME_FILE,
                ContentResolver.SCHEME_CONTENT,
                ContentResolver.SCHEME_ANDROID_RESOURCE,
                "data",
            )

        /** Whether we read this ourselves. All other addresses are for the [MediaLoader]. */
        fun isLocal(address: String): Boolean = Uri.parse(address).scheme in SCHEMES

        /** Makes an address of a path, because a playlist names its parts relative to an address. */
        fun addressOf(uri: String): String {
            val address = if (uri.startsWith("/")) Uri.fromFile(File(uri)) else Uri.parse(uri).normalizeScheme()
            return address.toString()
        }
    }
}

/** Leaves out ".mp4" and the like, but not the end of "Vol. 2" or of "Berlin.2026". */
internal fun String.withoutEnding(): String {
    val ending = substringAfterLast('.', "")
    val isEnding = ending.length in 2..4 && ending.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' }
    return if (isEnding && ending.any { !it.isDigit() } && length > ending.length + 1) dropLast(ending.length + 1) else this
}

private const val ASSETS = "/android_asset/"

private val Uri.isAsset: Boolean
    get() = scheme == ContentResolver.SCHEME_FILE && path.orEmpty().startsWith(ASSETS)

private val Uri.assetPath: String
    get() = path.orEmpty().removePrefix(ASSETS)

/** Whether it is a file, or a part of one. A pipe has no size and no places. */
private val AssetFileDescriptor.isWhole: Boolean
    get() = length >= 0 && parcelFileDescriptor.statSize >= 0

/** Reads a file at any place. */
private class FileSource(private val file: AssetFileDescriptor) : ByteSource {
    private val channel = FileInputStream(file.fileDescriptor).channel

    override val size = file.length

    override suspend fun read(position: Long, into: ByteBuffer): Int = channel.read(into, file.startOffset + position)

    override fun close() {
        channel.close() // it leaves the file open
        file.close()
    }
}

/** Reads from the front to the back, and leaves out what nobody asks for. */
private class StreamSource(private val stream: InputStream, override val size: Long?) : ByteSource {
    private val channel = Channels.newChannel(stream)
    private var at = 0L

    override suspend fun read(position: Long, into: ByteBuffer): Int {
        while (at < position) {
            val skipped = stream.skip(position - at)
            if (skipped <= 0) return -1
            at += skipped
        }
        return channel.read(into).also { if (it > 0) at += it }
    }

    override fun close(): Unit = channel.close()
}

/** The bytes that an address with `data:` holds itself. */
internal fun bytesOf(address: String): ByteArray {
    val (head, body) = address.split(",", limit = 2).takeIf { it.size == 2 } ?: listOf(address, "")
    val bytes = unescaped(body)
    if (!head.endsWith(";base64", ignoreCase = true)) return bytes
    return try {
        Base64.decode(bytes, Base64.DEFAULT)
    } catch (error: IllegalArgumentException) {
        throw XvpException.Damaged("base64: ${error.message}")
    }
}

/** Turns "%41" into the byte 0x41. `Uri.decode` cannot do that, because it makes a text of them. */
private fun unescaped(text: String): ByteArray {
    val from = text.encodeToByteArray()
    val to = ByteBuffer.allocate(from.size)
    var at = 0
    while (at < from.size) {
        val isEscape = from[at] == '%'.code.toByte() && at + 2 < from.size
        val code = if (isEscape) from.decodeToString(at + 1, at + 3).toIntOrNull(radix = 16) else null
        to.put(code?.toByte() ?: from[at])
        at += if (code == null) 1 else 3
    }
    return to.array().copyOf(to.position())
}
