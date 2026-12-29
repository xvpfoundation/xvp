@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp

import android.graphics.Typeface
import java.nio.BufferUnderflowException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.time.Duration
import kotlin.time.Duration.Companion.nanoseconds

// What Kotlin and Rust tell each other. The other side is `crates/xvp-android/src/wire`, and the tests of both sides
// read the same samples.
//
// Numbers have their lowest byte first. A text has its length in front, a list has its size there, and what can be
// missing has a byte that says whether it is there.

/** What the picture and the sound of a film have in common. In the order of Rust. */
internal enum class Lane {
    Picture,
    Sound,
}

/** Something that Kotlin wants. An item is known by the number of the command that has opened it. */
internal sealed interface Command {

    data class Open(val opening: Opening) : Command

    data object Play : Command

    data object Pause : Command

    data class Seek(val number: Int, val to: Duration) : Command

    data class Step(val number: Int, val isForward: Boolean) : Command

    data class SetRate(val rate: Double) : Command

    /** [choice] is a place in the list of the [News.Offer]. Null leaves it to Rust. */
    data class Select(val lane: Lane, val choice: Int?) : Command

    /**
     * @property second more of them to show as well, by their place in the [News.Offer]. Only [Opening.Script]s can be
     *   that. Null for none
     * @property delay show all of them so much later
     */
    data class ShowSubtitles(
        val choice: SubtitleChoice,
        val second: Int? = null,
        val delay: Duration = Duration.ZERO,
    ) : Command

    /** Null for no longer. The range ends with the item. */
    data class SetRepeatedRange(val range: ClosedRange<Duration>?) : Command

    /** Play the sound so much later than the pictures. It counts for all items. */
    data class SetAudioDelay(val delay: Duration) : Command

    /** How the sound sounds. It counts for all items. */
    data class SetEffects(val effects: AudioEffects) : Command

    /** One more file with subtitles for the open item. If Rust has made a [News.Offer] already, it makes another one. */
    data class AddSubtitles(val script: Opening.Script) : Command

    data class Prefer(val wishes: Wishes) : Command

    data object SkipAd : Command

    /** From 0 to 1. */
    data class SetVolume(val volume: Double) : Command

    data class SetOnline(val isOnline: Boolean) : Command

    /** Give back what nobody needs right now. */
    data object Rest : Command

    data class Responded(val item: Int, val id: Int, val reply: Reply) : Command

    data class Finished(val item: Int, val id: Int) : Command

    data class Broke(val item: Int, val id: Int, val cause: Cause) : Command

    /** This item comes next. Null for none. */
    data class Prepare(val opening: Opening?) : Command

    /**
     * The [item] is open from now on, because Rust has gone on with it, see [News.Followed]. Whatever was said before this
     * is about the item before.
     */
    data class Follow(val item: Int, val number: Int) : Command

    /** Let go of the item, and of all that it needs. */
    data object Close : Command

    /**
     * Ask for a small picture. It replaces the last question.
     *
     * @property number comes back with the answer
     * @property position null when nobody needs a picture any more
     * @property size the most pixels that a side of the picture has, if Rust makes it
     */
    data class Preview(val number: Int, val position: Duration?, val size: Int = 0) : Command

    /** Why a download has ended too early. In the order of Rust. */
    enum class Cause {
        /** The connection is gone. */
        Lost,

        /** Nothing arrived for too long. */
        Timeout,

        /** It is of no use to try again. */
        Refused,
    }
}

/** An item, and how to begin with it. */
internal data class Opening(
    /** The number of the command that opens it. All news about the item have it. */
    val item: Int,
    val address: String,
    /** Set if the media is on this device. */
    val file: MediaFile? = null,
    val backups: List<String> = emptyList(),
    val kind: Kind = Kind.Unknown,
    val start: Duration? = null,
    /** Where to stop, as if the media ended there. */
    val end: Duration? = null,
    /** What time it is, counted from 1970. */
    val date: Duration = Duration.ZERO,
    val clientData: ClientData? = null,
    val playsAds: Boolean = false,
    val embeddedFonts: Boolean = false,
    val plays: Boolean = false,
    val rate: Double = 1.0,
    /** They stand in the [News.Offer] behind the subtitles of the media. */
    val scripts: List<Script> = emptyList(),
    val wishes: Wishes = Wishes(),
) {
    /** What the address leads to. In the order of Rust. */
    enum class Kind {
        Unknown,
        Stream,
        Film,
    }

    /** Subtitles in a file of their own. Rust asks for the file with a [News.Fetch] once somebody wants to read them. */
    data class Script(
        val address: String,
        val label: String? = null,
        val language: String? = null,
        val isForced: Boolean = false,
        val isCaptions: Boolean = false,
    )
}

/**
 * A part of an open file.
 *
 * @property descriptor belongs to Rust once this was sent, which closes it in any case
 */
internal data class MediaFile(val descriptor: Int, val offset: Long, val length: Long)

/** What a delivery network gets to know, see [Cmcd]. */
internal data class ClientData(val content: String, val session: String, val inHeaders: Boolean)

/** What Rust chooses by. */
internal data class Wishes(
    /** The languages of the sound, the best one first. */
    val languages: List<String> = emptyList(),
    /** Whether the sound should say what can be seen. Null if nobody cares. */
    val hasDescription: Boolean? = null,
    val subtitles: SubtitleRules = SubtitleRules(),
    val maxHeight: Int? = null,
    val maxBitrate: Long? = null,
    val allowsHdr: Boolean = false,
    /** The size of the view in pixels. Null until it is known. */
    val surface: Pair<Int, Int>? = null,
    val liveDistance: Duration? = null,
    /** So many seconds that were played stay in memory. 0 for the usual. */
    val history: Int = 0,
    val prefersSoftware: Boolean = false,
    /** Whether the display may go dark for a moment to refresh in step with a film. */
    val matchesFrameRate: Boolean = false,
)

/** Which subtitles are on if nobody chooses, see [SubtitlePreference]. */
internal data class SubtitleRules(
    val languages: List<String> = emptyList(),
    val always: Boolean = false,
    val onlyForced: Boolean = false,
    val prefersCaptions: Boolean = false,
)

internal sealed interface SubtitleChoice {

    /** By the [SubtitleRules]. */
    data object Automatic : SubtitleChoice

    data object Off : SubtitleChoice

    /** A place in the list of the [News.Offer]. */
    data class Track(val index: Int) : SubtitleChoice
}

/** What a server says before the first byte. */
internal data class Reply(
    val status: Int,
    val length: Long? = null,
    val range: String? = null,
    val version: String? = null,
    val date: String? = null,
    /** Ask again after this. */
    val wait: Duration? = null,
    /** Where the answer comes from in the end. */
    val address: String,
    /** The name of a radio station. */
    val station: String? = null,
    /** So many bytes lie between two notes about the song. */
    val interval: Int? = null,
    /** Whether it comes from this device, see [NEARBY]. */
    val isNearby: Boolean = false,
)

/** Something that Rust tells. */
internal sealed interface News {

    /** What it is about. */
    val item: Int

    /** Get this from a server. */
    data class Fetch(
        override val item: Int,
        val id: Int,
        val address: String,
        /** The first and the last byte. */
        val range: LongRange?,
        val isHeadOnly: Boolean,
        val reason: Reason,
        val skipsCache: Boolean,
        val isAnonymous: Boolean,
        /** Give up if nothing arrives for this long. */
        val patience: Duration?,
        val headers: Map<String, String>,
    ) : News {
        /** In the order of Rust. */
        enum class Reason {
            Manifest,
            Media,
            Key,
            Text,
            Preview,
            Service,
        }
    }

    /** Nobody needs this download any more. */
    data class Cancel(override val item: Int, val id: Int) : News

    /** What happens, once the command with this [number] is carried out. */
    data class Status(override val item: Int, val number: Int, val phase: Phase, val attempt: Int) : News {
        /** In the order of Rust. */
        enum class Phase {
            Loading,
            Paused,
            Playing,
            Buffering,
            Reconnecting,
            Ended,
            Failed,
        }
    }

    data class Timeline(
        override val item: Int,
        val start: Duration,
        val end: Duration,
        val isLive: Boolean,
        /** How far from the end a live stream plays. */
        val distance: Duration,
    ) : News

    /**
     * What there is to choose from.
     *
     * @property missing pictures and sound that nothing on this device decodes. If that is all its sound, a film plays
     *   without any.
     */
    data class Offer(
        override val item: Int,
        val pictures: List<Quality>,
        val sounds: List<Quality>,
        val subtitles: List<Subtitle>,
        val missing: List<Quality> = emptyList(),
        val twoSubtitles: Boolean = false,
    ) : News

    /** This is chosen now, by its place in the [Offer]. */
    data class Chosen(override val item: Int, val lane: Lane, val choice: Int) : News

    /** These are to be seen from now on. */
    data class Cues(
        override val item: Int,
        val cues: List<EngineCue>,
        val fonts: Map<String, Typeface> = emptyMap(),
    ) : News

    /** The date at position zero, counted from 1970. */
    data class Date(override val item: Int, val date: Duration?) : News

    /** The stream marks something at [position], usually ahead of the viewer. */
    data class Range(
        override val item: Int,
        val position: Duration,
        val id: String,
        val kind: String?,
        /** Counted from 1970. */
        val date: Duration,
        val duration: Duration?,
        /** As the playlist writes them. */
        val attributes: String,
    ) : News

    /** The manifest announces something at [position], usually ahead of the viewer. */
    class Message(
        override val item: Int,
        val position: Duration,
        val duration: Duration?,
        val scheme: String,
        val value: String?,
        /** An unsigned number. */
        val id: Long,
        val data: ByteArray,
        val title: String?,
    ) : News

    /** What the service says about the whole stream. */
    data class Session(override val item: Int, val data: List<SessionData>) : News

    /** What the file says about itself. */
    data class About(override val item: Int, val tags: Map<String, String>, val chapters: List<Chapter>) : News {
        data class Chapter(val start: Duration, val end: Duration, val title: String)
    }

    /** The picture of the film, as the file has it. */
    class Cover(override val item: Int, val image: ByteArray) : News

    class Font(override val item: Int, val family: String, val bytes: ByteArray) : News

    /** The picture for the [Command.Preview] with this [number]. Null if there is none. */
    data class Preview(override val item: Int, val number: Int, val picture: Picture?) : News {

        sealed interface Picture

        /** One cell of an [image] in JPEG, PNG or whatever the service has. */
        class Cell(val column: Int, val row: Int, val columns: Int, val rows: Int, val image: ByteArray) : Picture

        /** Line after line, with four bytes for each pixel, as in `Bitmap.Config.ARGB_8888`. */
        class Pixels(val width: Int, val height: Int, val pixels: ByteArray) : Picture
    }

    /** Something is gone, and playback goes on without it. */
    data class Lost(override val item: Int, val problem: Problem) : News

    /** The item is over. A [Status] follows. */
    data class Failed(override val item: Int, val number: Int, val problem: Problem) : News

    /**
     * Rust cannot play this at all. Perhaps somebody else can. A [Status] follows.
     *
     * @property missing what nothing on this device decodes, as MIME types
     * @property needsFfmpeg whether the app lacks the add-on that would most likely play it
     */
    data class Declined(
        override val item: Int,
        val number: Int,
        val reason: String,
        val missing: List<String> = emptyList(),
        val needsFfmpeg: Boolean = false,
    ) : News

    /** The viewer sees this ad now, or sees the item again. */
    data class Ad(override val item: Int, val ad: Spot?) : News {
        /**
         * @property id names the break in the stream
         * @property index which ad of the break it is, from 0
         * @property count how many there are in the break
         * @property duration how long it is, if that is known
         * @property canSkip whether [Command.SkipAd] works now
         * @property offersSkip whether the service wants a button for that now
         */
        data class Spot(
            val id: String,
            val index: Int,
            val count: Int,
            val duration: Duration?,
            val canSkip: Boolean,
            val offersSkip: Boolean,
        )
    }

    /** These subtitles are on, by their place in the [Offer], or none. */
    data class SubtitlesOn(override val item: Int, val choice: Int?) : News

    /** The picture that the command with this [number] wanted is on the screen, or its sound can be heard. */
    data class Ready(override val item: Int, val number: Int) : News

    /** The viewer sees or hears the item, since so long [ago]. After its end it can begin once more. */
    data class Begun(override val item: Int, val ago: Duration) : News

    /**
     * The item is over, and Rust plays the [next] one already, which had to get ready. It waits for a [Command.Follow] or
     * a [Command.Open].
     *
     * @property number the last command that has moved the item. Rust has not carried out any later one
     */
    data class Followed(override val item: Int, val number: Int, val next: Int) : News

    /**
     * Nobody can read this one of the [Opening.scripts]. Rust shows it no longer, and tries it again if somebody chooses
     * it anew.
     */
    data class Useless(override val item: Int, val script: Int, val problem: Problem) : News

    /** The pictures have this size now, with square pixels and upright. */
    data class PictureSize(override val item: Int, val width: Int, val height: Int) : News

    /** This decoder works from now on. */
    data class Decoder(override val item: Int, val lane: Lane, val name: String) : News

    /** A decoder or a sound device gave up, and another one goes on. */
    data class Recovered(override val item: Int, val name: String, val detail: String) : News

    /** Nothing decodes this sound, so the film plays without it. */
    data class Mute(override val item: Int, val codec: String) : News

    /** No decoder or sound device is left that works. [Failed] follows. */
    data class Broken(override val item: Int, val name: String, val detail: String) : News

    /** There is a mistake in XVP. The player does nothing any more. */
    data class Mistake(override val item: Int, val detail: String) : News

    companion object {
        /** Reads a message. Null if that is damaged, which would be a mistake in XVP. */
        fun decode(message: ByteArray): News? {
            val from = MessageReader(message)
            val news =
                try {
                    from.news()
                } catch (_: BufferUnderflowException) {
                    null
                }
            if (news == null || !from.isAtEnd) {
                logError("Rust says something that nobody understands, of kind ${message.firstOrNull()}")
                return null
            }
            return news
        }
    }
}

/** A quality of the picture, or some sound. */
internal data class Quality(
    val label: String?,
    val mimeType: String?,
    val language: String?,
    val bitrate: Long,
    val size: Pair<Int, Int>?,
    val frameRate: Double?,
    val channels: Int?,
    val range: Range,
    val isDescription: Boolean,
    val isMachineGenerated: Boolean = false,
    val isTranslation: Boolean = false,
) {
    /** In the order of Rust. */
    enum class Range {
        Sdr,
        Hlg,
        Pq,
    }
}

internal data class Subtitle(
    val label: String?,
    val language: String?,
    /** Empty if they are in a file of their own. */
    val codec: String,
    val isForced: Boolean,
    /** Whether they also say what can be heard. */
    val isCaptions: Boolean,
    /** Where it is in the pictures, such as "CC1", if it is there. */
    val service: String?,
    val isMachineGenerated: Boolean = false,
    val isTranslation: Boolean = false,
)

/** A subtitle as Rust describes it. */
internal data class EngineCue(
    val start: Duration,
    val end: Duration,
    val text: String,
    val styles: List<Style>,
    val place: Place?,
    /** Whether it is one of [Command.ShowSubtitles.second]. */
    val isSecond: Boolean,
    /** What to show in place of a text. */
    val picture: Picture? = null,
    val appearance: Appearance? = null,
) {
    /** A single ASS frame. Sizes and distances are fractions of the video height. */
    data class Appearance(
        val size: Float,
        val outline: Edge?,
        val shadow: Edge?,
        val opacity: Float = 1f,
        val scaleX: Float = 1f,
        val scaleY: Float = 1f,
        val rotation: Float = 0f,
        val karaoke: List<Syllable> = emptyList(),
    )

    data class Edge(val size: Float, val color: Int)

    data class Syllable(val start: Int, val end: Int, val progress: Float, val secondary: Int, val outline: Boolean)

    /** The letters from [start] on up to the one before [end]. Each bit of [flags] is a look. */
    data class Style(
        val start: Int,
        val end: Int,
        val flags: Int,
        val color: Int? = null,
        val family: String? = null,
    )

    /** Numbers are parts of the picture, from 0 to 1. */
    data class Place(
        val x: Double,
        val y: Double,
        val anchorX: Double,
        val anchorY: Double,
        val line: Int?,
        val size: Double?,
        val align: Double,
        val isPhysical: Boolean,
        val hasLogicalAnchor: Boolean,
        val direction: Direction,
        val region: Region?,
    )

    /** In the order of Rust. */
    enum class Direction {
        Horizontal,
        Left,
        Right,
    }

    data class Region(val index: Int, val lines: Int, val scrollsUp: Boolean)

    /**
     * Where it lies on the picture of the film, in parts of that from 0 to 1.
     *
     * @property number stays the same for as long as it is on the screen
     * @property pixels only come with the first message that has it
     */
    class Picture(
        val number: Int,
        val left: Double,
        val top: Double,
        val width: Double,
        val height: Double,
        val pixels: News.Preview.Pixels?,
        val png: ByteArray? = null,
    )
}

/** Why something does not work, as Rust sees it. */
internal data class Problem(
    val kind: Kind,
    /** The status of HTTP. */
    val status: Int = 0,
    /** Ask again after this. */
    val wait: Duration? = null,
    /** What is missing, or what is wrong. */
    val details: List<String> = emptyList(),
    /** Whether the app lacks the add-on that would most likely decode what is missing. */
    val needsFfmpeg: Boolean = false,
) {
    /** In the order of Rust. */
    enum class Kind {
        Network,
        Timeout,
        Http,
        Refused,

        /** Nothing decodes the types in [details]. */
        Decoder,

        /** No quality can be played. */
        Quality,

        /** XVP does not know what [details] names. */
        Feature,
        Media,
        Other,
    }
}

/** Writes the message for Rust. */
internal fun Command.encode(): ByteArray = MessageWriter().also { it.command(this) }.toByteArray()

internal class MessageWriter {
    private var bytes = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN)

    private fun room(size: Int): ByteBuffer {
        if (bytes.remaining() < size) {
            val larger = ByteBuffer.allocate(maxOf(bytes.capacity() * 2, bytes.position() + size))
            bytes = larger.order(ByteOrder.LITTLE_ENDIAN).put(toByteArray())
        }
        return bytes
    }

    fun toByteArray(): ByteArray = bytes.array().copyOf(bytes.position())

    fun byte(value: Int) {
        room(Byte.SIZE_BYTES).put(value.toByte())
    }

    fun flag(value: Boolean): Unit = byte(if (value) 1 else 0)

    fun int(value: Int) {
        room(Int.SIZE_BYTES).putInt(value)
    }

    fun long(value: Long) {
        room(Long.SIZE_BYTES).putLong(value)
    }

    fun real(value: Double) {
        room(Double.SIZE_BYTES).putDouble(value)
    }

    fun time(value: Duration): Unit = long(value.inWholeNanoseconds)

    fun raw(value: ByteArray) {
        int(value.size)
        room(value.size).put(value)
    }

    fun text(value: String): Unit = raw(value.encodeToByteArray())

    fun <T : Any> maybe(value: T?, write: (T) -> Unit) {
        flag(value != null)
        value?.let(write)
    }

    fun <T> list(values: List<T>, write: (T) -> Unit) {
        int(values.size)
        values.forEach(write)
    }

    fun command(command: Command) {
        when (command) {
            is Command.Open -> {
                byte(1)
                opening(command.opening)
            }
            Command.Play -> byte(2)
            Command.Pause -> byte(3)
            is Command.Seek -> {
                byte(4)
                int(command.number)
                time(command.to)
            }
            is Command.Step -> {
                byte(5)
                int(command.number)
                flag(command.isForward)
            }
            is Command.SetRate -> {
                byte(6)
                real(command.rate)
            }
            is Command.Select -> {
                byte(7)
                byte(command.lane.ordinal)
                int(command.choice ?: NONE)
            }
            is Command.ShowSubtitles -> {
                byte(8)
                when (val choice = command.choice) {
                    SubtitleChoice.Automatic -> maybe(null, ::int)
                    SubtitleChoice.Off -> maybe(NONE, ::int)
                    is SubtitleChoice.Track -> maybe(choice.index, ::int)
                }
                int(command.second ?: NONE)
                time(command.delay)
            }
            is Command.Prefer -> {
                byte(9)
                wishes(command.wishes)
            }
            Command.SkipAd -> byte(10)
            is Command.SetVolume -> {
                byte(11)
                real(command.volume)
            }
            is Command.SetOnline -> {
                byte(12)
                flag(command.isOnline)
            }
            Command.Rest -> byte(13)
            is Command.Responded -> {
                byte(14)
                int(command.item)
                int(command.id)
                reply(command.reply)
            }
            is Command.Finished -> {
                byte(15)
                int(command.item)
                int(command.id)
            }
            is Command.Broke -> {
                byte(16)
                int(command.item)
                int(command.id)
                byte(command.cause.ordinal)
            }
            is Command.Prepare -> {
                byte(17)
                maybe(command.opening, ::opening)
            }
            is Command.Follow -> {
                byte(23)
                int(command.item)
                int(command.number)
            }
            Command.Close -> byte(18)
            is Command.Preview -> {
                byte(19)
                int(command.number)
                maybe(command.position, ::time)
                int(command.size)
            }
            is Command.SetRepeatedRange -> {
                byte(20)
                maybe(command.range) {
                    time(it.start)
                    time(it.endInclusive)
                }
            }
            is Command.SetAudioDelay -> {
                byte(21)
                time(command.delay)
            }
            is Command.AddSubtitles -> {
                byte(22)
                script(command.script)
            }
            is Command.SetEffects -> {
                byte(24)
                real(command.effects.pitch.toDouble())
                list(command.effects.equalizer) { real(it.toDouble()) }
            }
        }
    }

    private fun opening(opening: Opening) {
        int(opening.item)
        text(opening.address)
        maybe(opening.file) {
            int(it.descriptor)
            long(it.offset)
            long(it.length)
        }
        list(opening.backups, ::text)
        byte(opening.kind.ordinal)
        maybe(opening.start, ::time)
        maybe(opening.end, ::time)
        time(opening.date)
        maybe(opening.clientData) {
            text(it.content)
            text(it.session)
            flag(it.inHeaders)
        }
        byte((if (opening.playsAds) 1 else 0) or (if (opening.embeddedFonts) 2 else 0))
        flag(opening.plays)
        real(opening.rate)
        list(opening.scripts, ::script)
        wishes(opening.wishes)
    }

    private fun script(script: Opening.Script) {
        text(script.address)
        maybe(script.label, ::text)
        maybe(script.language, ::text)
        flag(script.isForced)
        flag(script.isCaptions)
    }

    private fun wishes(wishes: Wishes) {
        list(wishes.languages, ::text)
        maybe(wishes.hasDescription, ::flag)
        list(wishes.subtitles.languages, ::text)
        flag(wishes.subtitles.always)
        flag(wishes.subtitles.onlyForced)
        flag(wishes.subtitles.prefersCaptions)
        maybe(wishes.maxHeight, ::int)
        maybe(wishes.maxBitrate, ::long)
        flag(wishes.allowsHdr)
        maybe(wishes.surface) { (width, height) ->
            int(width)
            int(height)
        }
        maybe(wishes.liveDistance, ::time)
        int(wishes.history)
        flag(wishes.prefersSoftware)
        flag(wishes.matchesFrameRate)
    }

    private fun reply(reply: Reply) {
        int(reply.status)
        maybe(reply.length, ::long)
        maybe(reply.range, ::text)
        maybe(reply.version, ::text)
        maybe(reply.date, ::text)
        maybe(reply.wait, ::time)
        text(reply.address)
        maybe(reply.station, ::text)
        maybe(reply.interval, ::int)
        flag(reply.isNearby)
    }

    private companion object {
        /** Stands for no place in a list. */
        const val NONE = -1
    }
}

/** Reads the answer of [Native.playlist]: the address and the title of each entry. */
internal fun decodeList(message: ByteArray): List<Pair<String, String>> = MessageReader(message).pairs()

/** Reads an answer to [Question.Next]. [explain] knows what has been thrown before. */
internal fun decodeStep(message: ByteArray, explain: (Problem) -> XvpException): DownloadStep =
    MessageReader(message).step(explain)

/** Reads the answer to [Question.Progress]. */
internal fun decodeProgress(message: ByteArray): DownloadProgress = MessageReader(message).progress()

/** Reads the answer to [Question.Find]. */
internal fun decodeStoredFile(message: ByteArray): StoredFile = MessageReader(message).storedFile()

/** Reads fields. Each function throws a [BufferUnderflowException] if the message is over too early. */
private class MessageReader(message: ByteArray) {
    private val bytes = ByteBuffer.wrap(message).order(ByteOrder.LITTLE_ENDIAN)

    val isAtEnd: Boolean
        get() = !bytes.hasRemaining()

    private fun byte(): Int = bytes.get().toInt() and 0xff

    private fun flag(): Boolean = byte() != 0

    private fun int(): Int = bytes.getInt()

    private fun long(): Long = bytes.getLong()

    private fun real(): Double = bytes.getDouble()

    private fun time(): Duration = long().nanoseconds

    private fun raw(): ByteArray {
        val size = int()
        // A wrong size must not take all memory.
        if (size !in 0..bytes.remaining()) throw BufferUnderflowException()
        return ByteArray(size).also(bytes::get)
    }

    private fun text(): String = raw().decodeToString()

    private inline fun <T> maybe(read: () -> T): T? = if (flag()) read() else null

    private inline fun <T> list(read: () -> T): List<T> {
        val size = int()
        if (size < 0) throw BufferUnderflowException()
        // As above, so nothing is set aside for the size.
        return buildList { repeat(size) { add(read()) } }
    }

    private inline fun <reified T : Enum<T>> choice(): T =
        enumValues<T>().getOrElse(byte()) { throw BufferUnderflowException() }

    fun pairs(): List<Pair<String, String>> = list { text() to text() }

    fun news(): News? {
        val kind = byte()
        val item = int()
        return when (kind) {
            1 -> fetch(item)
            2 -> News.Cancel(item, id = int())
            3 -> News.Status(item, number = int(), phase = choice(), attempt = int())
            4 -> News.Timeline(item, start = time(), end = time(), isLive = flag(), distance = time())
            5, 30 ->
                News.Offer(
                    item,
                    pictures = list { quality() },
                    sounds = list { quality() },
                    subtitles = list { subtitle() },
                    missing = list { quality() },
                    twoSubtitles = kind == 30,
                )
            6 -> News.Chosen(item, lane = choice(), choice = int())
            7 -> News.Cues(item, cues = list { cue() })
            8 -> News.Date(item, date = maybe { time() })
            9 ->
                News.Range(
                    item,
                    position = time(),
                    id = text(),
                    kind = maybe { text() },
                    date = time(),
                    duration = maybe { time() },
                    attributes = text(),
                )
            10 ->
                News.About(
                    item,
                    tags = pairs().toMap(),
                    chapters = list { News.About.Chapter(start = time(), end = time(), title = text()) },
                )
            11 -> News.Cover(item, image = raw())
            12 -> News.Preview(item, number = int(), picture = picture())
            13 -> News.Lost(item, problem = problem())
            14 -> News.Failed(item, number = int(), problem = problem())
            15 ->
                News.Declined(
                    item,
                    number = int(),
                    reason = text(),
                    missing = list { text() },
                    needsFfmpeg = flag(),
                )
            16 ->
                News.Ad(
                    item,
                    ad =
                        maybe {
                            News.Ad.Spot(
                                id = text(),
                                index = int(),
                                count = int(),
                                duration = maybe { time() },
                                canSkip = flag(),
                                offersSkip = flag(),
                            )
                        },
                )
            17 -> News.SubtitlesOn(item, choice = maybe { int() })
            18 -> News.Useless(item, script = int(), problem = problem())
            19 -> News.Begun(item, ago = time())
            20 -> News.Ready(item, number = int())
            21 -> News.PictureSize(item, width = int(), height = int())
            22 -> News.Decoder(item, lane = choice(), name = text())
            23 -> News.Recovered(item, name = text(), detail = text())
            24 -> News.Mute(item, codec = text())
            25 -> News.Broken(item, name = text(), detail = text())
            26 -> News.Mistake(item, detail = text())
            27 -> News.Followed(item, number = int(), next = int())
            28 ->
                News.Message(
                    item,
                    position = time(),
                    duration = maybe { time() },
                    scheme = text(),
                    value = maybe { text() },
                    id = long(),
                    data = raw(),
                    title = maybe { text() },
                )
            29 -> News.Session(item, data = list { sessionData() })
            31 -> News.Font(item, family = text(), bytes = raw())
            else -> null
        }
    }

    private fun fetch(item: Int) =
        News.Fetch(
            item,
            id = int(),
            address = text(),
            range = maybe { long()..long() },
            isHeadOnly = flag(),
            reason = choice(),
            skipsCache = flag(),
            isAnonymous = flag(),
            patience = maybe { time() },
            headers = pairs().toMap(),
        )

    private fun picture(): News.Preview.Picture? =
        when (byte()) {
            1 -> News.Preview.Cell(int(), int(), int(), int(), raw())
            2 -> pixels()
            else -> null
        }

    private fun quality() =
        Quality(
            label = maybe { text() },
            mimeType = maybe { text() },
            language = maybe { text() },
            bitrate = long(),
            size = maybe { int() to int() },
            frameRate = maybe { real() },
            channels = maybe { int() },
            range = choice(),
            isDescription = flag(),
            isMachineGenerated = flag(),
            isTranslation = flag(),
        )

    private fun subtitle() =
        Subtitle(
            label = maybe { text() },
            language = maybe { text() },
            codec = text(),
            isForced = flag(),
            isCaptions = flag(),
            isMachineGenerated = flag(),
            isTranslation = flag(),
            service = maybe { text() },
        )

    private fun sessionData(): SessionData {
        val id = text()
        val language = maybe { text() }
        val value = text()
        return maybe { SessionData(id, language, uri = text(), isJson = !flag()) } ?: SessionData(id, language, value)
    }

    private fun cue(): EngineCue {
        val start = time()
        val end = time()
        val text = text()
        val styles = list {
            val from = int()
            val until = int()
            val flags = byte()
            EngineCue.Style(from, until, flags and 127, color = if (flags and 128 != 0) int() else null)
        }
        val place = maybe { place() }
        val picture = maybe { drawing() }
        val flags = byte()
        var appearance: EngineCue.Appearance? = null
        val combined =
            if (flags and 2 == 0) styles
            else {
                val base = EngineCue.Style(0, text.length, byte(), color = int(), family = text())
                appearance = appearance()
                // A leading ASS override can also have contributed an inline style.
                listOf(base) + styles.filterNot {
                    (it.color == null || it.color == base.color) && (it.flags and base.flags) == it.flags
                }
            }
        return EngineCue(start, end, text, combined, place, flags and 1 != 0, picture, appearance)
    }

    private fun appearance(): EngineCue.Appearance {
        fun edge() = maybe { EngineCue.Edge(real().toFloat(), int()) }
        val style = EngineCue.Appearance(real().toFloat(), edge(), edge())
        if (!flag()) return style
        return style.copy(
            opacity = real().toFloat(),
            scaleX = real().toFloat(),
            scaleY = real().toFloat(),
            rotation = real().toFloat(),
            karaoke = list { EngineCue.Syllable(int(), int(), real().toFloat(), int(), flag()) },
        )
    }

    private fun drawing(): EngineCue.Picture {
        val number = int()
        val left = real()
        val top = real()
        val width = real()
        val height = real()
        val kind = byte()
        return EngineCue.Picture(
            number,
            left,
            top,
            width,
            height,
            pixels = if (kind == 1) pixels() else null,
            png = if (kind == 2) raw() else null,
        )
    }

    private fun pixels() = News.Preview.Pixels(width = int(), height = int(), raw())

    private fun place() =
        EngineCue.Place(
            x = real(),
            y = real(),
            anchorX = real(),
            anchorY = real(),
            line = maybe { int() },
            size = maybe { real() },
            align = real(),
            isPhysical = flag(),
            hasLogicalAnchor = flag(),
            direction = choice(),
            region = maybe { EngineCue.Region(index = byte(), lines = byte(), scrollsUp = flag()) },
        )

    fun step(explain: (Problem) -> XvpException): DownloadStep =
        when (val kind = byte()) {
            0 -> DownloadStep.Wait(until = maybe { time() })
            1 -> DownloadStep.Complete
            2,
            3 ->
                DownloadStep.Load(
                    name = text(),
                    uri = text(),
                    range = maybe { long()..long() },
                    purpose = choice<News.Fetch.Reason>().purpose,
                    isFile = kind == 3,
                )
            4 -> DownloadStep.Write(name = text(), body = raw())
            5 -> DownloadStep.Delete(name = text())
            else ->
                DownloadStep.Stop(
                    if (flag()) explain(problem()) else XvpException.Download(DownloadProblem.named(text()))
                )
        }

    fun progress() =
        DownloadProgress(bytes = long(), total = maybe { long() }, fraction = real().toFloat(), fits = flag())

    fun storedFile() =
        StoredFile(total = long(), parts = list { StoredFile.Part(name = text(), range = long()..long()) })

    private fun problem() =
        Problem(
            kind = choice(),
            status = int(),
            wait = maybe { time() },
            details = list { text() },
            needsFfmpeg = flag(),
        )
}
