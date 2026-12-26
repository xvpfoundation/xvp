package com.xvpfoundation.xvp.downloads

import androidx.compose.runtime.Immutable
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.XvpException
import java.util.Objects

/** Something that is on the device, or on its way there. */
@Immutable
public class Download
internal constructor(
    /** What to give to a player. */
    public val media: Media,
    /** What it does now, or how it has ended. */
    public val status: DownloadStatus,
    /** Bytes of the film or the stream that have arrived. It is 0 until [totalBytes] is known. */
    public val receivedBytes: Long,
    /**
     * How large it will be. Null until that is known. For a stream it can be a guess that gets better, because many
     * servers do not say it.
     */
    public val totalBytes: Long?,
    /** From 0 to 1, for a bar. It never goes back. Null until the size is known. */
    public val fraction: Float?,
) {
    /** For previews and tests. */
    public constructor(
        media: Media,
        status: DownloadStatus,
        receivedBytes: Long = 0,
        totalBytes: Long? = null,
    ) : this(
        media,
        status,
        receivedBytes,
        totalBytes,
        totalBytes?.let { if (it > 0) (receivedBytes.toFloat() / it).coerceIn(0f, 1f) else 0f },
    )

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is Download &&
                media == other.media &&
                status == other.status &&
                receivedBytes == other.receivedBytes &&
                totalBytes == other.totalBytes &&
                fraction == other.fraction

    override fun hashCode(): Int = Objects.hash(media, status, receivedBytes, totalBytes, fraction)

    override fun toString(): String =
        "Download(media=$media, status=$status, receivedBytes=$receivedBytes, totalBytes=$totalBytes)"
}

/** What a download does. The list is complete, so a `when` needs no `else`. */
@Immutable
public sealed interface DownloadStatus {

    /** For a network, or for another download. */
    public data object Waiting : DownloadStatus

    /** It loads now. Only one download does so at a time. */
    public data object Running : DownloadStatus

    /** It waits for [Downloads.resume], or for another [Downloads.add]. */
    public data object Paused : DownloadStatus

    /** All of it is on the device. */
    public data object Done : DownloadStatus

    /** It cannot go on by itself. [Downloads.resume] tries again, and keeps what is there. */
    public class Failed(
        /** Such as [XvpException.Download] for a live stream or a full disk. */
        public val error: XvpException
    ) : DownloadStatus {
        override fun equals(other: Any?): Boolean = this === other || other is Failed && error == other.error

        override fun hashCode(): Int = error.hashCode()

        override fun toString(): String = "Failed(error=$error)"
    }
}

/** What to download of an item with several qualities and languages. A film in a file always comes as it is. */
@Immutable
public class DownloadOptions(
    /** The best quality up to so many lines. Null for the best one. */
    public val maxHeight: Int? = 720,
    audioLanguages: List<String> = emptyList(),
    subtitleLanguages: List<String> = emptyList(),
    /** Waits for a network that costs nothing. */
    public val needsUnmetered: Boolean = true,
) {
    /**
     * Such as "de" or "pt-BR". All of them that the stream has. Empty for the one that suits the languages of the device
     * best, as in a player without a wish of its own.
     */
    public val audioLanguages: List<String> = audioLanguages.toList()

    /** Empty for none but the forced ones. */
    public val subtitleLanguages: List<String> = subtitleLanguages.toList()

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is DownloadOptions &&
                maxHeight == other.maxHeight &&
                audioLanguages == other.audioLanguages &&
                subtitleLanguages == other.subtitleLanguages &&
                needsUnmetered == other.needsUnmetered

    override fun hashCode(): Int = Objects.hash(maxHeight, audioLanguages, subtitleLanguages, needsUnmetered)

    override fun toString(): String =
        "DownloadOptions(maxHeight=$maxHeight, audioLanguages=$audioLanguages, " +
            "subtitleLanguages=$subtitleLanguages, needsUnmetered=$needsUnmetered)"
}
