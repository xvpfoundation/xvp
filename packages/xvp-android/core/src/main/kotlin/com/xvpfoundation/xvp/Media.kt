package com.xvpfoundation.xvp

import android.os.Parcel
import android.os.Parcelable
import androidx.compose.runtime.Immutable
import java.util.Objects
import kotlin.time.Duration

/**
 * What to play. Plain data: it opens nothing, and can be made again in each composition.
 *
 * All positions in the API are times of the media itself. They do not slide in a live stream, and a clip does not start
 * at zero.
 *
 * It fits into a `Bundle`, so `rememberSaveable`, `SavedStateHandle` and the extras of an `Intent` take it as it is. The
 * bytes may change with each release, so do not keep them for longer. Android ends an app that saves more than about 1 MB
 * in all. A usual item has less than 1 kB, but keep a long queue somewhere else, and save only where it is.
 */
@Immutable
@OptIn(ExperimentalVersionOverloading::class)
public class Media(
    /**
     * An address (`https`, `content`, `file`, `android.resource`, `data`), a path on the disk, or an address that your
     * [MediaLoader] understands. From a picker take `uri.toString()`, for a file in the app
     * `file:///android_asset/intro.mp4` or `android.resource://com.example.app/raw/intro`.
     */
    public val uri: String,
    /**
     * Names the item for the player and the [ResumeStore]. The same ID is the same item. Give one of your own if the
     * address can change, for example because it carries a token.
     */
    public val id: String = uri,
    /**
     * The first line, such as the name of a film. Null for what the file says, or else its name if it is on this
     * device.
     */
    public val title: String? = null,
    /** The second line: who sings, or the name of the show. */
    public val artist: String? = null,
    /** The album that a song is from. Null for what the file says. */
    public val album: String? = null,
    /** The address of a picture. The poster, the lock screen and the notification show it. */
    public val artwork: String? = null,
    /** Where to start. Null for where the viewer stopped last time, or where the media wants to start. */
    public val start: Duration? = null,
    /** Plays only this part. Up to the end of the media: `5.minutes..Duration.INFINITE`. */
    public val clip: ClosedRange<Duration>? = null,
    headers: Map<String, String> = emptyMap(),
    backups: List<String> = emptyList(),
    subtitles: List<SubtitleFile> = emptyList(),
    chapters: List<Chapter> = emptyList(),
    markers: List<Marker> = emptyList(),
    /** Playback data that a delivery network gets with each request. Null sends nothing. */
    public val cmcd: Cmcd? = null,
    /** Whether to play the ad breaks that the stream announces. */
    public val playsAds: Boolean = true,
    /** What it is, such as `application/x-mpegURL`, if the address does not tell. Null finds it out. */
    public val mimeType: String? = null,
    /** Loads the fonts of ASS subtitles from Matroska attachments. Only enable this for films you trust. */
    @param:IntroducedAt("1") public val embeddedFonts: Boolean = false,
) : Parcelable {
    /** Headers for each request to the server of [uri]. They never go to another server. */
    public val headers: Map<String, String> = headers.frozen()

    /** Other addresses of the same show, for when this one is down. The first two count. */
    public val backups: List<String> = backups.frozen()

    /** Subtitles in files of their own. */
    public val subtitles: List<SubtitleFile> = subtitles.frozen()

    /** Chapters in place of those in the file. */
    public val chapters: List<Chapter> = chapters.frozen()

    /** Places that the controls offer to skip. */
    public val markers: List<Marker> = markers.frozen()

    /** The same item with some things changed. */
    public fun copy(
        uri: String = this.uri,
        id: String = this.id,
        title: String? = this.title,
        artist: String? = this.artist,
        album: String? = this.album,
        artwork: String? = this.artwork,
        start: Duration? = this.start,
        clip: ClosedRange<Duration>? = this.clip,
        headers: Map<String, String> = this.headers,
        backups: List<String> = this.backups,
        subtitles: List<SubtitleFile> = this.subtitles,
        chapters: List<Chapter> = this.chapters,
        markers: List<Marker> = this.markers,
        cmcd: Cmcd? = this.cmcd,
        playsAds: Boolean = this.playsAds,
        mimeType: String? = this.mimeType,
        @IntroducedAt("1") embeddedFonts: Boolean = this.embeddedFonts,
    ): Media =
        Media(
            uri = uri,
            id = id,
            title = title,
            artist = artist,
            album = album,
            artwork = artwork,
            start = start,
            clip = clip,
            headers = headers,
            backups = backups,
            subtitles = subtitles,
            chapters = chapters,
            markers = markers,
            cmcd = cmcd,
            playsAds = playsAds,
            mimeType = mimeType,
            embeddedFonts = embeddedFonts,
        )

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is Media &&
                uri == other.uri &&
                id == other.id &&
                title == other.title &&
                artist == other.artist &&
                album == other.album &&
                artwork == other.artwork &&
                start == other.start &&
                clip == other.clip &&
                headers == other.headers &&
                backups == other.backups &&
                subtitles == other.subtitles &&
                chapters == other.chapters &&
                markers == other.markers &&
                cmcd == other.cmcd &&
                playsAds == other.playsAds &&
                mimeType == other.mimeType &&
                embeddedFonts == other.embeddedFonts

    override fun hashCode(): Int =
        Objects.hash(
            uri,
            id,
            title,
            artist,
            album,
            artwork,
            start,
            clip,
            headers,
            backups,
            subtitles,
            chapters,
            markers,
            cmcd,
            playsAds,
            mimeType,
            embeddedFonts,
        )

    /** Has no address and no header, and only what tells items apart, because it is a part of many others. */
    override fun toString(): String = "Media(id=${printed(id)}, title=$title)"

    /** Always 0, because there is no file descriptor in the parcel. */
    override fun describeContents(): Int = 0

    /** Writes the item into [dest]. Only the same release of the SDK can read it. */
    override fun writeToParcel(dest: Parcel, flags: Int) {
        for (text in listOf(uri, id, title, artist, album, artwork, mimeType)) dest.writeString(text)
        dest.writeMaybe(start) { dest.writeTime(it) }
        dest.writeMaybe(clip) {
            dest.writeTime(it.start)
            dest.writeTime(it.endInclusive)
        }
        dest.writePairs(headers)
        dest.writeStringList(backups)
        dest.writeTypedList(subtitles)
        dest.writeTypedList(chapters)
        dest.writeTypedList(markers)
        dest.writeMaybe(cmcd) { it.writeToParcel(dest, flags) }
        dest.writeFlag(playsAds)
        dest.writeFlag(embeddedFonts)
    }

    internal companion object {
        @JvmField
        val CREATOR: Parcelable.Creator<Media> = creator {
            Media(
                uri = readText(),
                id = readText(),
                title = readString(),
                artist = readString(),
                album = readString(),
                artwork = readString(),
                mimeType = readString(),
                start = readMaybe { readTime() },
                clip = readMaybe { readTime()..readTime() },
                headers = readPairs(),
                backups = readTexts(),
                subtitles = readValues(SubtitleFile.CREATOR),
                chapters = readValues(Chapter.CREATOR),
                markers = readValues(Marker.CREATOR),
                cmcd = readMaybe { Cmcd.CREATOR.createFromParcel(this) },
                playsAds = readFlag(),
                embeddedFonts = readFlag(),
            )
        }
    }
}

/**
 * Subtitles in a file of their own. Up to 2 MiB of text (SRT, WebVTT, ASS, TTML, SAMI, SCC, MPL2 or MicroDVD) or
 * 32 MiB of Blu-ray pictures (.sup).
 */
@Immutable
public class SubtitleFile(
    /** The address of the file, such as `https`, `content` or `file`. A path on the disk needs `file://` in front. */
    public val uri: String,
    /** Such as "de" or "pt-BR". */
    public val language: String? = null,
    /**
     * A name for the menu, such as "For children". It stands behind the language, unless it names that itself. Null for
     * the language alone.
     */
    public val label: String? = null,
    /** For everybody, also while subtitles are off, such as the words of an alien. */
    public val isForced: Boolean = false,
    /** Also says what can be heard, for viewers who cannot hear it. */
    public val isCaptions: Boolean = false,
) : Parcelable {
    override fun equals(other: Any?): Boolean =
        this === other ||
            other is SubtitleFile &&
                uri == other.uri &&
                language == other.language &&
                label == other.label &&
                isForced == other.isForced &&
                isCaptions == other.isCaptions

    override fun hashCode(): Int = Objects.hash(uri, language, label, isForced, isCaptions)

    /** Has no address. */
    override fun toString(): String =
        "SubtitleFile(language=$language, label=$label, isForced=$isForced, isCaptions=$isCaptions)"

    /** Always 0, because there is no file descriptor in the parcel. */
    override fun describeContents(): Int = 0

    /**
     * Writes the address and all that is known of the file, but not the file. Only the same release of the SDK can read
     * it.
     */
    override fun writeToParcel(dest: Parcel, flags: Int) {
        for (text in listOf(uri, language, label)) dest.writeString(text)
        dest.writeFlag(isForced)
        dest.writeFlag(isCaptions)
    }

    internal companion object {
        @JvmField
        val CREATOR: Parcelable.Creator<SubtitleFile> = creator {
            SubtitleFile(
                uri = readText(),
                language = readString(),
                label = readString(),
                isForced = readFlag(),
                isCaptions = readFlag(),
            )
        }
    }
}

/** A part that the controls offer to skip. */
@Immutable
public class Marker(
    /** What the part is. The button in the controls is named after it. */
    public val kind: MarkerKind,
    /** Where the part begins, as a time of the media. */
    public val start: Duration,
    /** Null for the end of the media. */
    public val end: Duration? = null,
) : Parcelable {
    override fun equals(other: Any?): Boolean =
        this === other || other is Marker && kind == other.kind && start == other.start && end == other.end

    override fun hashCode(): Int = Objects.hash(kind, start, end)

    override fun toString(): String = "Marker(kind=$kind, start=$start, end=$end)"

    /** Always 0, because there is no file descriptor in the parcel. */
    override fun describeContents(): Int = 0

    /** Writes the marker into [dest]. Only the same release of the SDK can read it. */
    override fun writeToParcel(dest: Parcel, flags: Int) {
        dest.writeString(kind.toString())
        dest.writeTime(start)
        dest.writeMaybe(end) { dest.writeTime(it) }
    }

    internal companion object {
        @JvmField
        val CREATOR: Parcelable.Creator<Marker> = creator {
            Marker(kind = MarkerKind.named(readText()), start = readTime(), end = readMaybe { readTime() })
        }
    }
}

/** What a [Marker] marks. More kinds can come, so a `when` needs an `else`. */
@JvmInline
public value class MarkerKind private constructor(private val name: String) {

    override fun toString(): String = name

    public companion object {
        /** The titles at the beginning. */
        public val Intro: MarkerKind = MarkerKind("Intro")

        /** What happened before. */
        public val Recap: MarkerKind = MarkerKind("Recap")
        /**
         * The names at the end. Without a [Marker.end], skipping them opens the next item of the queue if there is one.
         */
        public val Credits: MarkerKind = MarkerKind("Credits")

        internal fun named(name: String) = MarkerKind(name)
    }
}

/** What a delivery network learns about playback, by the CMCD standard. */
@Immutable
public class Cmcd(
    /** Names the media for the delivery network. */
    public val contentId: String,
    /** Names this playback. Null for a new one each time the item is opened. */
    public val sessionId: String? = null,
    /** Sends headers instead of a part of the address. The server has to allow them. */
    public val inHeaders: Boolean = false,
) : Parcelable {
    override fun equals(other: Any?): Boolean =
        this === other ||
            other is Cmcd &&
                contentId == other.contentId &&
                sessionId == other.sessionId &&
                inHeaders == other.inHeaders

    override fun hashCode(): Int = Objects.hash(contentId, sessionId, inHeaders)

    /** Leaves out the session, because that can lead to a viewer. */
    override fun toString(): String = "Cmcd(contentId=${printed(contentId)}, inHeaders=$inHeaders)"

    /** Always 0, because there is no file descriptor in the parcel. */
    override fun describeContents(): Int = 0

    /** Writes all three properties into [dest]. Only the same release of the SDK can read it. */
    override fun writeToParcel(dest: Parcel, flags: Int) {
        dest.writeString(contentId)
        dest.writeString(sessionId)
        dest.writeFlag(inHeaders)
    }

    internal companion object {
        @JvmField
        val CREATOR: Parcelable.Creator<Cmcd> = creator {
            Cmcd(contentId = readText(), sessionId = readString(), inHeaders = readFlag())
        }
    }
}
