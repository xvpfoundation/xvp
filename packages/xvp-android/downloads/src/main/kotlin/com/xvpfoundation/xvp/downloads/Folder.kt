@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.downloads

import com.xvpfoundation.xvp.DownloadPlanner
import com.xvpfoundation.xvp.DownloadProblem
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.XvpException
import java.io.File
import java.io.FileNotFoundException
import java.io.FileOutputStream
import java.io.IOException
import java.io.InvalidClassException
import java.io.ObjectInputStream
import java.io.ObjectOutputStream
import java.io.Serializable
import java.security.MessageDigest
import org.json.JSONException
import org.json.JSONObject

/**
 * What the disk has of one download. A file gets its name when all of it is there, so whatever has a name is right, and
 * a process can end at any moment.
 *
 * `item.json` is ours, and `files` belongs to the plan. In `extras` is each [Extra].
 */
internal class Folder(private val root: File) {
    val files = File(root, "files")
    val extras = File(root, "extras")
    private val item = File(root, "item.json")
    private val error = File(root, "error")

    /** Null if there is no download, or none any more. */
    fun read(): Entry? {
        val names = root.list() ?: return null // a file of the app
        if (item.name !in names) {
            // The process has ended while it was deleting this, or before there was more.
            root.deleteRecursively()
            return null
        }
        return try {
            Entry(JSONObject(item.readText()), root.name, readError())
        } catch (error: IOException) {
            logWarning("A download cannot be read", error)
            null
        } catch (error: JSONException) {
            logWarning("A download cannot be read", error)
            null
        }
    }

    private fun readError(): XvpException? =
        try {
            ObjectInputStream(error.inputStream().buffered()).use { it.readObject() } as? XvpException
        } catch (_: FileNotFoundException) {
            null
        } catch (_: InvalidClassException) {
            null // another release of the app has written it
        } catch (error: IOException) {
            logWarning("Nobody can read why a download has failed", error)
            null
        } catch (_: ClassNotFoundException) {
            null // as above, after R8 has given it another name
        }

    fun write(entry: Entry) {
        root.mkdirs()
        val status = entry.status
        item.replace { it.write(entry.toJson().toString().encodeToByteArray()) }
        // It is good to know, but nothing depends on it. Without it, the download tries again.
        if (status is DownloadStatus.Failed) error.replace { ErrorStream(it).apply { writeObject(status.error) }.flush() }
    }

    /** The state for [DownloadPlanner]. */
    fun state(): ByteArray? =
        try {
            File(files, DownloadPlanner.STATE).readBytes()
        } catch (_: FileNotFoundException) {
            null
        }

    /** From now on this is no download. What is left of it goes at the latest when the next process [reads][read] it. */
    fun forget() {
        item.delete()
    }

    /** Deletes everything. What tells that it is a download goes first, so nobody finds a half one. */
    fun delete() {
        forget()
        root.deleteRecursively()
    }

    companion object {
        /** The name of the folder for an ID, which can hold any characters. */
        fun nameOf(id: String): String =
            MessageDigest.getInstance("SHA-256").digest(id.encodeToByteArray()).copyOf(16).toHexString()

        fun isName(name: String): Boolean = name.length == 32 && name.all { it in '0'..'9' || it in 'a'..'f' }
    }
}

/** The cause can be an exception of the app, with a connection in it that nobody can write. That is left out. */
private class ErrorStream(file: FileOutputStream) : ObjectOutputStream(file) {
    init {
        val _ = enableReplaceObject(true)
    }

    override fun replaceObject(value: Any?): Any? = value as? Serializable
}

/** Subtitles or the picture that the app has named in the [Entry.media], and the name of the file for it. */
internal class Extra(val uri: String, val name: String)

/**
 * All of them that are not on this device already. A new query is most likely a new token, so the name comes from the
 * rest of the address. If several differ only in their query, their order tells which is which.
 */
internal fun Entry.extras(): List<Extra> =
    (media.subtitles.map { it.uri } + listOfNotNull(media.artwork))
        .filter { it.startsWith("https:", ignoreCase = true) || it.startsWith("http:", ignoreCase = true) }
        .distinct()
        .groupBy(::pathOf)
        .flatMap { (path, alike) -> alike.mapIndexed { index, uri -> Extra(uri, "${Folder.nameOf(path)}-$index") } }

/** An address without what can change from one day to the next. */
internal fun pathOf(uri: String): String = uri.substringBefore('#').substringBefore('?')

/** The name of a file that is not complete. No plan has one like it. */
internal fun File.unfinished(): File = File(parentFile, "_$name")

/** Writes a small file. Whoever reads it sees the old one or the new one. */
internal fun File.replace(write: (FileOutputStream) -> Unit) {
    parentFile?.mkdirs()
    val new = unfinished()
    FileOutputStream(new).use {
        write(it)
        it.fd.sync()
    }
    new.finish(this)
}

/** Gives a file its name, when all of it is on the disk. */
internal fun File.finish(into: File) {
    if (!renameTo(into)) throw IOException("A file cannot get its name")
}

/** What to tell the app if the disk does not take a file. */
internal fun IOException.asXvpException(): XvpException {
    // Android has the text of Linux in it, whichever class has written.
    val isFull = generateSequence<Throwable>(this) { it.cause }.any { "No space left" in it.message.orEmpty() }
    return if (isFull) XvpException.Download(DownloadProblem.Space) else XvpException.Storage(this)
}
