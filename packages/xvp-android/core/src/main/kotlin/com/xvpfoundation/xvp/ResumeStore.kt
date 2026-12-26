package com.xvpfoundation.xvp

import android.content.Context
import android.util.AtomicFile
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.nio.ByteBuffer
import java.security.MessageDigest
import kotlin.time.Duration
import kotlin.time.Duration.Companion.nanoseconds

/**
 * Remembers where a viewer stopped. Write your own to keep it on your server. Calls come from a background thread, one
 * after the other. What they throw goes to the log, and playback goes on.
 */
public interface ResumeStore {

    /** Asked before an item opens that has no [Media.start]. Null for the beginning. */
    public suspend fun load(mediaId: String): Duration?

    /**
     * Told when the player pauses, seeks or leaves an item, and every ten seconds while it plays. A null [position] means
     * that the item was seen to its end, also if the viewer leaves during the closing credits, which are the last three
     * percent, or during the ads behind them. It is zero where nobody looks for their place: in the first ten seconds, in
     * a film shorter than three minutes and in sound shorter than ten. Live streams are never told.
     *
     * @param duration how long the item is, for a list that shows how much is left. Null if nobody knows
     */
    public suspend fun save(mediaId: String, position: Duration?, duration: Duration?)

    public companion object {

        /** Keeps the last thousand items in a file of the app. */
        public fun onDisk(context: Context): ResumeStore = DiskResumeStore(context.applicationContext)
    }
}

/** Looks for its folder only on a background thread, because even that can touch the disk. */
private class DiskResumeStore(private val context: Context) : ResumeStore {

    private val places by lazy { ResumeFile.at(File(context.filesDir, "xvp-resume")) }

    override suspend fun load(mediaId: String): Duration? = places[mediaId]

    override suspend fun save(mediaId: String, position: Duration?, duration: Duration?) {
        places[mediaId] = position
    }
}

/**
 * Where the viewer stopped in the last thousand items. The file says nothing about what they have seen, because an ID can
 * be an address with a token: of each one it has only a hash.
 */
internal class ResumeFile(file: File) {

    private val file = AtomicFile(file)

    /** The one that was told last is at the end. Read once, because nobody else writes the file. */
    private val places: LinkedHashMap<Key, Duration> by lazy(::read)

    @Synchronized operator fun get(mediaId: String): Duration? = places[Key(mediaId)]

    @Synchronized
    operator fun set(mediaId: String, position: Duration?) {
        val key = Key(mediaId)
        val before = places.remove(key)
        if (position != null) places[key] = position
        if (places.size > SIZE) places.remove(places.keys.first())
        // At the end of each film that was not there, too.
        if (before != position) write()
    }

    private fun read(): LinkedHashMap<Key, Duration> {
        val places = LinkedHashMap<Key, Duration>()
        try {
            DataInputStream(file.openRead().buffered()).use { from ->
                if (from.readInt() != FORMAT) return places
                repeat(from.readInt()) { places[Key(from.readLong(), from.readLong())] = from.readLong().nanoseconds }
            }
        } catch (_: FileNotFoundException) {
            // Nothing was saved yet.
        } catch (error: IOException) {
            logWarning("The file with the places where the viewer stopped cannot be read", error)
        }
        return places
    }

    private fun write() {
        val stream = file.startWrite()
        try {
            val to = DataOutputStream(stream.buffered())
            to.writeInt(FORMAT)
            to.writeInt(places.size)
            for ((key, position) in places) {
                to.writeLong(key.high)
                to.writeLong(key.low)
                to.writeLong(position.inWholeNanoseconds)
            }
            to.flush()
            file.finishWrite(stream)
        } catch (error: IOException) {
            file.failWrite(stream)
            throw error
        }
    }

    /** The first half of the SHA-256 of an ID. */
    private data class Key(val high: Long, val low: Long) {
        private constructor(hash: ByteBuffer) : this(hash.getLong(), hash.getLong())

        constructor(mediaId: String) :
            this(ByteBuffer.wrap(MessageDigest.getInstance("SHA-256").digest(mediaId.encodeToByteArray())))
    }

    companion object {
        /** Several players of an app can write the same file, so there is one object for it in the process. */
        private val files = HashMap<File, ResumeFile>()

        fun at(file: File): ResumeFile = synchronized(files) { files.getOrPut(file) { ResumeFile(file) } }

        /** Changes with the way in which the file is written. */
        private const val FORMAT = 0x58565001

        private const val SIZE = 1000
    }
}
