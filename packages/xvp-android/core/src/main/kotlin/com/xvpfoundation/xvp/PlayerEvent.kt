package com.xvpfoundation.xvp

import androidx.compose.runtime.Immutable
import java.util.Objects
import kotlin.time.Duration

/** Something that happened, for statistics. More classes can come, so a `when` needs an `else`. */
@Immutable
public abstract class PlayerEvent internal constructor() {

    /** The item that it happened to. */
    public abstract val media: Media

    /** The first picture or sound of an item is there. */
    @Immutable
    public class Started(
        override val media: Media,
        /** From the wish to play until now. */
        public val delay: Duration,
    ) : PlayerEvent() {

        override fun equals(other: Any?): Boolean =
            this === other || other is Started && media == other.media && delay == other.delay

        override fun hashCode(): Int = Objects.hash(media, delay)

        override fun toString(): String = "Started(media=$media, delay=$delay)"
    }

    /**
     * An item is over: played, left or failed. It comes once for each item that was opened, always as the last event.
     */
    @Immutable
    public class Finished(
        override val media: Media,
        /** Whether it was played, left or failed. */
        public val reason: FinishReason,
        /** Why it failed. Null if it did not. */
        public val error: XvpException? = null,
        /** How it went until then, as in [XvpPlayer.statistics]. */
        public val statistics: PlaybackStatistics = PlaybackStatistics(),
    ) : PlayerEvent() {

        override fun equals(other: Any?): Boolean =
            this === other ||
                other is Finished &&
                    media == other.media &&
                    reason == other.reason &&
                    error == other.error &&
                    statistics == other.statistics

        override fun hashCode(): Int = Objects.hash(media, reason, error, statistics)

        override fun toString(): String =
            "Finished(media=$media, reason=$reason, error=$error, statistics=$statistics)"
    }

    /**
     * Nobody can read a file with subtitles, and playback goes on without it. It stays in [Tracks.subtitles], and is loaded
     * again when the viewer chooses it once more.
     */
    @Immutable
    public class SubtitlesFailed(
        override val media: Media,
        /** One of [Media.subtitles], where [XvpPlayer.addSubtitles] puts them, too. */
        public val file: SubtitleFile,
        /** Why nobody can read it. */
        public val error: XvpException,
    ) : PlayerEvent() {

        override fun equals(other: Any?): Boolean =
            this === other || other is SubtitlesFailed && media == other.media && file == other.file && error == other.error

        override fun hashCode(): Int = Objects.hash(media, file, error)

        override fun toString(): String = "SubtitlesFailed(media=$media, file=$file, error=$error)"
    }

    /** Something failed, and playback goes on without it, such as a decoder or a server. */
    @Immutable
    public class Recovered(
        override val media: Media,
        /** What failed. */
        public val error: XvpException,
    ) : PlayerEvent() {

        override fun equals(other: Any?): Boolean =
            this === other || other is Recovered && media == other.media && error == other.error

        override fun hashCode(): Int = Objects.hash(media, error)

        override fun toString(): String = "Recovered(media=$media, error=$error)"
    }

    /**
     * The media says something about a moment: a date range of an HLS playlist, an event of a DASH manifest such as a
     * SCTE-35 message, or the song that a station plays. Most come some time before their [start], and again after a seek.
     */
    @Immutable
    public class TimedMetadata(
        override val media: Media,
        /** What kind of data it is, such as `urn:scte:scte35:2013:bin`. */
        public val scheme: String,
        /** The name that the stream gives it, the same when it comes again. Null if it has none, such as a song. */
        public val id: String? = null,
        /** The moment that it is about, as a time of the media. */
        public val start: Duration = Duration.ZERO,
        /** How long it lasts. Null if the media does not say. */
        public val duration: Duration? = null,
        values: Map<String, String> = emptyMap(),
        /** The bytes as they are. Null if there are none. Do not write into them. */
        public val data: ByteArray? = null,
    ) : PlayerEvent() {

        /** What can be read as text, by name. An event of a manifest can have a "value" and a "title". */
        public val values: Map<String, String> = values.frozen()

        override fun equals(other: Any?): Boolean =
            this === other ||
                other is TimedMetadata &&
                    media == other.media &&
                    scheme == other.scheme &&
                    id == other.id &&
                    start == other.start &&
                    duration == other.duration &&
                    values == other.values &&
                    data.contentEquals(other.data)

        override fun hashCode(): Int =
            Objects.hash(media, scheme, id, start, duration, values, data.contentHashCode())

        /** Has only the names of the values, because radio stations send addresses there. */
        override fun toString(): String =
            "TimedMetadata(media=$media, scheme=$scheme, id=${id?.let(::printed)}, start=$start, duration=$duration, " +
                "values=${values.keys}, data=${data?.size})"
    }

    /**
     * An ad begins.
     *
     * @property ad the one that begins
     */
    @Immutable
    public class AdStarted(override val media: Media, public val ad: Ad) : PlayerEvent() {

        override fun equals(other: Any?): Boolean =
            this === other || other is AdStarted && media == other.media && ad == other.ad

        override fun hashCode(): Int = Objects.hash(media, ad)

        override fun toString(): String = "AdStarted(media=$media, ad=$ad)"
    }

    /** An ad is over. */
    @Immutable
    public class AdFinished(
        override val media: Media,
        /** The ad that is over. */
        public val ad: Ad,
        /** Whether the viewer left it with [XvpPlayer.skipAd]. */
        public val wasSkipped: Boolean = false,
    ) : PlayerEvent() {

        override fun equals(other: Any?): Boolean =
            this === other ||
                other is AdFinished && media == other.media && ad == other.ad && wasSkipped == other.wasSkipped

        override fun hashCode(): Int = Objects.hash(media, ad, wasSkipped)

        override fun toString(): String = "AdFinished(media=$media, ad=$ad, wasSkipped=$wasSkipped)"
    }
}

/** How an item ended. More can come, so a `when` needs an `else`. */
@JvmInline
public value class FinishReason private constructor(private val name: String) {

    override fun toString(): String = name

    public companion object {

        /** It played to its end. */
        public val Ended: FinishReason = FinishReason("Ended")

        /** The viewer went to another item or away. */
        public val Left: FinishReason = FinishReason("Left")

        /** It could not be played, or not to its end. */
        public val Failed: FinishReason = FinishReason("Failed")
    }
}
