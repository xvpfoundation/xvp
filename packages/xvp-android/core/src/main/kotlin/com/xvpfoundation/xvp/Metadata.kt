package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.os.Parcel
import android.os.Parcelable
import androidx.compose.runtime.Immutable
import java.util.Objects
import kotlin.time.Duration

/** What a player knows about an item: for a title line, the lock screen and the poster. */
@Immutable
public class Metadata(
    /** What the app says, or else the file. If neither does, it is the name of the file, if it is on this device. */
    public val title: String? = null,
    /** The second line: who sings, or the name of the show. */
    public val artist: String? = null,
    /** What the app says, or else the file. Null if neither does. */
    public val album: String? = null,
    /** Loaded from [Media.artwork] or taken out of the file, at most 1024 pixels wide. */
    public val artwork: Bitmap? = null,
    tags: Map<String, String> = emptyMap(),
    sessionData: List<SessionData> = emptyList(),
) {
    /** All that the file says, by the names that FFmpeg uses, such as "date" or "genre". */
    public val tags: Map<String, String> = tags.frozen()

    /** What an HLS service says about the whole stream, such as its title in several languages. */
    public val sessionData: List<SessionData> = sessionData.frozen()

    /** Two pictures are the same only if they are one object. Looking at each pixel would take too long. */
    override fun equals(other: Any?): Boolean =
        this === other ||
            other is Metadata &&
                title == other.title &&
                artist == other.artist &&
                album == other.album &&
                artwork == other.artwork &&
                tags == other.tags &&
                sessionData == other.sessionData

    override fun hashCode(): Int = Objects.hash(title, artist, album, artwork, tags, sessionData)

    /** Has only the names of the tags, because some files keep addresses there. */
    override fun toString(): String =
        "Metadata(title=$title, artist=$artist, album=$album, artwork=${artwork?.run { "${width}x$height" }}, " +
            "tags=${tags.keys}, sessionData=${sessionData.map { printed(it.id) }})"
}

/** One thing that an HLS service says about the whole stream with `EXT-X-SESSION-DATA`. Do not trust it. */
@Immutable
public class SessionData(
    /** A name like "com.example.movie.title". */
    public val id: String,
    /** Such as "de" or "pt-BR". Null if the service does not say. */
    public val language: String? = null,
    /** Null if it is in a file. */
    public val value: String? = null,
    /** The address of that file. The player never loads it. */
    public val uri: String? = null,
    /** Whether the file is JSON. Otherwise it can be anything. */
    public val isJson: Boolean = false,
) {
    override fun equals(other: Any?): Boolean =
        this === other ||
            other is SessionData &&
                id == other.id &&
                language == other.language &&
                value == other.value &&
                uri == other.uri &&
                isJson == other.isJson

    override fun hashCode(): Int = Objects.hash(id, language, value, uri, isJson)

    /** Without the value and the address, because a service can put anything there. */
    override fun toString(): String = "SessionData(id=${printed(id)}, language=$language, isJson=$isJson)"
}

/** A part of the media that has a name. */
@Immutable
public class Chapter(
    /** The name of the chapter. */
    public val title: String,
    /** Where it begins, as a time of the media. */
    public val start: Duration,
    /** Null if it goes up to the next one. */
    public val end: Duration? = null,
) : Parcelable {
    override fun equals(other: Any?): Boolean =
        this === other || other is Chapter && title == other.title && start == other.start && end == other.end

    override fun hashCode(): Int = Objects.hash(title, start, end)

    override fun toString(): String = "Chapter(title=$title, start=$start, end=$end)"

    /** Always 0, because there is no file descriptor in the parcel. */
    override fun describeContents(): Int = 0

    /** Writes the chapter into [dest]. Only the same release of the SDK can read it. */
    override fun writeToParcel(dest: Parcel, flags: Int) {
        dest.writeString(title)
        dest.writeTime(start)
        dest.writeMaybe(end) { dest.writeTime(it) }
    }

    internal companion object {
        @JvmField
        val CREATOR: Parcelable.Creator<Chapter> = creator {
            Chapter(title = readText(), start = readTime(), end = readMaybe { readTime() })
        }
    }
}

/** The ad that a viewer sees. */
@Immutable
public class Ad(
    /** Names the break in the stream. */
    public val id: String,
    /** Which ad of the break it is, from 0. */
    public val index: Int = 0,
    /** How many there are in the break. */
    public val count: Int = 1,
    /** How long it is. Null if nobody knows. */
    public val duration: Duration? = null,
    /** Whether [XvpPlayer.skipAd] works now. */
    public val canSkip: Boolean = false,
) {
    override fun equals(other: Any?): Boolean =
        this === other ||
            other is Ad &&
                id == other.id &&
                index == other.index &&
                count == other.count &&
                duration == other.duration &&
                canSkip == other.canSkip

    override fun hashCode(): Int = Objects.hash(id, index, count, duration, canSkip)

    override fun toString(): String =
        "Ad(id=${printed(id)}, index=$index, count=$count, duration=$duration, canSkip=$canSkip)"
}

/**
 * The size of the video in pixels as it is shown, turned the right way and with square pixels.
 *
 * @property width pixels from left to right
 * @property height pixels from top to bottom
 */
@Immutable
public class VideoSize(public val width: Int, public val height: Int) {

    /** How many times wider than high it is. */
    public val aspectRatio: Float
        get() = width.toFloat() / height

    override fun equals(other: Any?): Boolean =
        this === other || other is VideoSize && width == other.width && height == other.height

    override fun hashCode(): Int = Objects.hash(width, height)

    override fun toString(): String = "VideoSize(width=$width, height=$height)"
}
