@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp

import android.content.Context
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

// What `xvp-android-downloads` gets from the engine. Rust knows what belongs to a film or a stream. The artifact has the
// transport and the disk, and carries out one step after the other.

/** Makes plans. A test has one of its own, because Rust needs a device. */
@InternalXvpApi
public interface DownloadPlanner {

    /**
     * Begins with [media]. All of it is stored under this address, also if the plan gets another one later. Without
     * [audioLanguages] it takes the sound that a player would choose for the viewer.
     */
    public fun begin(
        media: Media,
        maxHeight: Int?,
        audioLanguages: List<String>,
        subtitleLanguages: List<String>,
    ): DownloadPlan

    /** Goes on from the file with the name [STATE]. Null if nobody can read that. */
    public fun resume(state: ByteArray): DownloadPlan?

    /** What a player gets of a download. Null if something is still missing. */
    public fun finished(state: ByteArray): DownloadCopy?

    public companion object {
        /** The name of the file with the state of a download. */
        public const val STATE: String = "download.xvp"

        /** The most bytes of a [DownloadStep.Load] into memory. Stop reading behind that. */
        public const val MOST_IN_MEMORY: Int = 8 shl 20

        /** The rules of the engine. */
        public fun of(context: Context): DownloadPlanner {
            SystemLoader.start(context) // a download can come before the first player
            return NativePlanner(context.applicationContext)
        }
    }
}

/**
 * One download on its way. Before the first [next], tell all files that are there. One call has to end before the next
 * one begins. All times are of one clock that never goes back.
 */
@InternalXvpApi
public interface DownloadPlan : AutoCloseable {

    /** The folder has this file, with this length. */
    public fun found(name: String, bytes: Long)

    /** Loads from this address from now on, for example because of a new token. The one that it has changes nothing. */
    public fun renew(uri: String)

    /** What to do now. Each [DownloadStep.Load] can go on beside the others. */
    public fun next(now: Duration): DownloadStep

    /**
     * Something is in memory.
     *
     * @param uri where it came from in the end
     * @param total the length of the whole file, if the server says it
     */
    public fun received(load: DownloadStep.Load, body: ByteArray, uri: String, total: Long?)

    /** Something is in its file. */
    public fun stored(load: DownloadStep.Load, bytes: Long, total: Long?)

    /** The [MediaLoader] has thrown. */
    public fun failed(load: DownloadStep.Load, cause: Exception, now: Duration)

    /** The server has answered with an error. */
    public fun refused(load: DownloadStep.Load, status: Int, headers: Map<String, String>, now: Duration)

    /** Not exactly those bytes came that were asked for. */
    public fun damaged(load: DownloadStep.Load, now: Duration)

    /**
     * How far the download is.
     *
     * @param arriving bytes that belong to no file yet
     * @param free bytes that the disk has room for
     */
    public fun progress(arriving: Long, free: Long): DownloadProgress
}

/** A download that is complete. Calls can come from everywhere. */
@InternalXvpApi
public interface DownloadCopy : AutoCloseable {

    /** Where the bytes of [range] are, or all. Null if the address does not belong to the download. */
    public fun find(uri: String, range: LongRange?): StoredFile?
}

/** What to do for a download. Names are those of files in its folder. */
@InternalXvpApi
public sealed interface DownloadStep {

    /**
     * Wait until a [Load] ends, or until this time.
     *
     * @property until the time to wait for, by the clock of [DownloadPlan.next]. Null if only the end of a [Load] helps
     */
    public data class Wait(public val until: Duration?) : DownloadStep

    /** Nothing is missing any more. */
    public data object Complete : DownloadStep

    /** Load this into a file, or into memory if it is not [isFile]. */
    public data class Load(
        /** The name of its file. A load into memory has one, too, and no other one on its way has the same. */
        public val name: String,
        /** Where to load it from. */
        public val uri: String,
        /** The first and the last byte. Null for all of it. */
        public val range: LongRange?,
        /** What it is for, as the [MediaLoader] gets to know it. */
        public val purpose: RequestPurpose,
        /** Whether it goes into a file. If not, it goes into memory, up to [DownloadPlanner.MOST_IN_MEMORY]. */
        public val isFile: Boolean,
    ) : DownloadStep {

        /** The request for it. The headers of [media] only go to its own server. */
        public fun request(media: Media): MediaRequest =
            MediaRequest(
                uri = uri,
                purpose = purpose,
                headers = media.headersFor(uri),
                range = range,
                timeout = 15.seconds,
                mediaId = media.id,
            )
    }

    /**
     * Write a small file before the next call.
     *
     * @property name the name of the file. One that is there already is replaced
     * @property body all that the file holds
     */
    public class Write(public val name: String, public val body: ByteArray) : DownloadStep

    /**
     * Delete a file before the next call.
     *
     * @property name the name of the file, which nothing needs any more
     */
    public data class Delete(public val name: String) : DownloadStep

    /**
     * Stop what is on its way, and do not tell the plan about it. Another call later tries again.
     *
     * @property error why the download cannot go on
     */
    public class Stop(public val error: XvpException) : DownloadStep
}

/** How far a download is. */
@InternalXvpApi
public data class DownloadProgress(
    /** Bytes that have arrived, also those of files that are not complete yet. */
    public val bytes: Long,
    /** A guess that gets better, as long as no server has said it. */
    public val total: Long?,
    /** From 0 to 1. It never goes back. */
    public val fraction: Float,
    /** Whether the disk has room for the rest, as far as [total] is right. */
    public val fits: Boolean,
)

/** Where a player finds what it asks for. */
@InternalXvpApi
public data class StoredFile(
    /** The length of all of it. */
    public val total: Long,
    /** One after the other. None if the range begins behind the end. */
    public val parts: List<Part>,
) {
    /**
     * These bytes of the file with this name.
     *
     * @property name the name of a file in the folder of the download
     * @property range the first and the last byte in that file
     */
    public data class Part(public val name: String, public val range: LongRange)
}

private class NativePlanner(private val context: Context) : DownloadPlanner {

    override fun begin(
        media: Media,
        maxHeight: Int?,
        audioLanguages: List<String>,
        subtitleLanguages: List<String>,
    ): DownloadPlan {
        val sound = context.soundLanguages(audioLanguages)
        val number = open(Origin.New(media.uri, maxHeight, sound, subtitleLanguages))
        check(number != 0L) { "Rust has not understood where a download begins" }
        return NativePlan(number)
    }

    override fun resume(state: ByteArray): DownloadPlan? =
        open(Origin.State(state)).takeIf { it != 0L }?.let(::NativePlan)

    override fun finished(state: ByteArray): DownloadCopy? =
        open(Origin.Complete(state)).takeIf { it != 0L }?.let(::NativeCopy)

    private fun open(origin: Origin): Long {
        Native.failure?.let { throw missingLibrary(it) }
        Decoders.announce(context) // Rust asks which quality can be played
        val message = origin.encode()
        return Native.openDownload(message, message.size)
    }
}

/** Rust stores a sound for each entry. One with several languages is a ranking, and brings only the best of them. */
internal fun Context.soundLanguages(chosen: List<String>): List<String> =
    chosen.ifEmpty { listOf(languages.joinToString(",")) }

private class NativePlan(private val number: Long) : DownloadPlan {
    private val trouble = Trouble(isLocal = false)

    override fun found(name: String, bytes: Long) = tell(Question.Found(name, bytes))

    override fun renew(uri: String) = tell(Question.Renew(uri))

    override fun next(now: Duration): DownloadStep =
        decodeStep(checkNotNull(ask(number, Question.Next(now))) { "Rust does not know the download" }, trouble::explain)

    override fun received(load: DownloadStep.Load, body: ByteArray, uri: String, total: Long?) =
        tell(Question.Received(load.name, body, uri, total))

    override fun stored(load: DownloadStep.Load, bytes: Long, total: Long?) =
        tell(Question.Stored(load.name, bytes, total))

    override fun failed(load: DownloadStep.Load, cause: Exception, now: Duration) {
        val failure =
            when (trouble.thrown(cause)) {
                Command.Cause.Lost -> Question.Failure.Lost
                Command.Cause.Timeout -> Question.Failure.Timeout
                Command.Cause.Refused -> Question.Failure.Refused
            }
        tell(Question.Failed(load.name, failure, now))
    }

    override fun refused(load: DownloadStep.Load, status: Int, headers: Map<String, String>, now: Duration) {
        trouble.answered(status, load.purpose)
        val wait = reply(status, headers, load.uri).wait
        tell(Question.Failed(load.name, Question.Failure.Http(status, wait), now))
    }

    override fun damaged(load: DownloadStep.Load, now: Duration) =
        tell(Question.Failed(load.name, Question.Failure.Damaged, now))

    override fun progress(arriving: Long, free: Long): DownloadProgress =
        decodeProgress(checkNotNull(ask(number, Question.Progress(arriving, free))) { "Rust does not know the download" })

    override fun close() = Native.closeDownload(number)

    /** Rust waits for each load. If it did not hear of one, the download would stand still for ever. */
    private fun tell(question: Question) {
        val _ = checkNotNull(ask(number, question)) { "Rust has not understood what happened to a download" }
    }
}

private class NativeCopy(private val number: Long) : DownloadCopy {

    override fun find(uri: String, range: LongRange?): StoredFile? =
        ask(number, Question.Find(uri, range?.first ?: 0, range?.last))?.let(::decodeStoredFile)

    override fun close() = Native.closeDownload(number)
}

private fun ask(number: Long, question: Question): ByteArray? {
    val message = question.encode()
    return Native.askDownload(number, message, message.size)
}

/** Where a download comes from. */
internal sealed interface Origin {
    data class New(val uri: String, val maxHeight: Int?, val audio: List<String>, val subtitles: List<String>) : Origin

    class State(val bytes: ByteArray) : Origin

    /** Only for playing. */
    class Complete(val bytes: ByteArray) : Origin
}

/** What Rust hears about a download, or is asked. */
internal sealed interface Question {
    data class Found(val name: String, val bytes: Long) : Question

    data class Renew(val uri: String) : Question

    data class Next(val now: Duration) : Question

    class Received(val name: String, val body: ByteArray, val uri: String, val total: Long?) : Question

    data class Stored(val name: String, val bytes: Long, val total: Long?) : Question

    data class Failed(val name: String, val failure: Failure, val now: Duration) : Question

    data class Progress(val arriving: Long, val free: Long) : Question

    data class Find(val uri: String, val first: Long, val last: Long?) : Question

    sealed interface Failure {
        data object Lost : Failure

        data object Timeout : Failure

        /** @property wait ask again after this, if the server says so */
        data class Http(val status: Int, val wait: Duration?) : Failure

        data object Refused : Failure

        data object Damaged : Failure
    }
}

internal fun Origin.encode(): ByteArray = MessageWriter().also { it.origin(this) }.toByteArray()

private fun MessageWriter.origin(origin: Origin) {
    when (origin) {
        is Origin.New -> {
            byte(1)
            text(origin.uri)
            maybe(origin.maxHeight, ::int)
            list(origin.audio, ::text)
            list(origin.subtitles, ::text)
        }
        is Origin.State -> {
            byte(2)
            raw(origin.bytes)
        }
        is Origin.Complete -> {
            byte(3)
            raw(origin.bytes)
        }
    }
}

internal fun Question.encode(): ByteArray = MessageWriter().also { it.question(this) }.toByteArray()

private fun MessageWriter.question(question: Question) {
    when (question) {
        is Question.Found -> {
            byte(1)
            text(question.name)
            long(question.bytes)
        }
        is Question.Renew -> {
            byte(2)
            text(question.uri)
        }
        is Question.Next -> {
            byte(3)
            time(question.now)
        }
        is Question.Received -> {
            byte(4)
            text(question.name)
            raw(question.body)
            text(question.uri)
            maybe(question.total, ::long)
        }
        is Question.Stored -> {
            byte(5)
            text(question.name)
            long(question.bytes)
            maybe(question.total, ::long)
        }
        is Question.Failed -> {
            byte(6)
            text(question.name)
            failure(question.failure)
            time(question.now)
        }
        is Question.Progress -> {
            byte(7)
            long(question.arriving)
            long(question.free)
        }
        is Question.Find -> {
            byte(8)
            text(question.uri)
            long(question.first)
            maybe(question.last, ::long)
        }
    }
}

private fun MessageWriter.failure(failure: Question.Failure) {
    when (failure) {
        Question.Failure.Lost -> byte(0)
        Question.Failure.Timeout -> byte(1)
        is Question.Failure.Http -> {
            byte(2)
            int(failure.status)
            maybe(failure.wait, ::time)
        }
        Question.Failure.Refused -> byte(3)
        Question.Failure.Damaged -> byte(4)
    }
}
