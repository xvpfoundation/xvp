package com.xvpfoundation.xvp

import androidx.compose.runtime.Immutable
import java.util.Objects
import kotlin.time.Duration

/** One request. `GET` in general, `HEAD` if [isHeadOnly], and `POST` if there is a [body]. */
@Immutable
public class MediaRequest(
    /** The address to load. */
    public val uri: String,
    /** What the answer is for. */
    public val purpose: RequestPurpose = RequestPurpose.Media,
    headers: Map<String, String> = emptyMap(),
    /** The first and the last byte. Null for all of it. */
    public val range: LongRange? = null,
    /** What to send. Do not write into it. */
    public val body: ByteArray? = null,
    /** Asks with `HEAD`, for the headers of the answer alone. */
    public val isHeadOnly: Boolean = false,
    /** Asks the server itself, because an answer from a cache would be of no use. */
    public val skipsCache: Boolean = false,
    /** Sends no cookies. */
    public val isAnonymous: Boolean = false,
    /** Gives up if nothing arrives for this long. Null waits. */
    public val timeout: Duration? = null,
    /** The [Media.id] that it belongs to. */
    public val mediaId: String? = null,
    /** Whether the server has just answered 401 or 403 to the same request. See [preparing]. */
    public val wasRefused: Boolean = false,
) {
    /** What to say to the server besides [range], which the [MediaLoader] turns into a header itself. */
    public val headers: Map<String, String> = headers.frozen()

    /** The same with some things changed. */
    public fun copy(
        uri: String = this.uri,
        purpose: RequestPurpose = this.purpose,
        headers: Map<String, String> = this.headers,
        range: LongRange? = this.range,
        body: ByteArray? = this.body,
        isHeadOnly: Boolean = this.isHeadOnly,
        skipsCache: Boolean = this.skipsCache,
        isAnonymous: Boolean = this.isAnonymous,
        timeout: Duration? = this.timeout,
        mediaId: String? = this.mediaId,
        wasRefused: Boolean = this.wasRefused,
    ): MediaRequest =
        MediaRequest(
            uri = uri,
            purpose = purpose,
            headers = headers,
            range = range,
            body = body,
            isHeadOnly = isHeadOnly,
            skipsCache = skipsCache,
            isAnonymous = isAnonymous,
            timeout = timeout,
            mediaId = mediaId,
            wasRefused = wasRefused,
        )

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is MediaRequest &&
                uri == other.uri &&
                purpose == other.purpose &&
                headers == other.headers &&
                range == other.range &&
                body.contentEquals(other.body) &&
                isHeadOnly == other.isHeadOnly &&
                skipsCache == other.skipsCache &&
                isAnonymous == other.isAnonymous &&
                timeout == other.timeout &&
                mediaId == other.mediaId &&
                wasRefused == other.wasRefused

    override fun hashCode(): Int =
        Objects.hash(
            uri,
            purpose,
            headers,
            range,
            body.contentHashCode(),
            isHeadOnly,
            skipsCache,
            isAnonymous,
            timeout,
            mediaId,
            wasRefused,
        )

    /** Has no address and no header, and says only how large the body is. */
    override fun toString(): String =
        "MediaRequest(purpose=$purpose, range=$range, body=${body?.size}, isHeadOnly=$isHeadOnly, " +
            "skipsCache=$skipsCache, isAnonymous=$isAnonymous, timeout=$timeout, " +
            "mediaId=${mediaId?.let(::printed)}, wasRefused=$wasRefused)"
}

/** What a request is for. More can come, so a `when` needs an `else`. */
@JvmInline
public value class RequestPurpose private constructor(private val name: String) {

    override fun toString(): String = name

    public companion object {

        /** What describes a stream. */
        public val Manifest: RequestPurpose = RequestPurpose("Manifest")

        /** Pictures and sound. */
        public val Media: RequestPurpose = RequestPurpose("Media")

        /** The key of an HLS stream with AES-128. */
        public val Key: RequestPurpose = RequestPurpose("Key")
        /** A [SubtitleFile], or a part of the subtitles of a stream. */
        public val Subtitles: RequestPurpose = RequestPurpose("Subtitles")

        /** Pictures for the timeline. Everything else is more urgent. */
        public val Thumbnail: RequestPurpose = RequestPurpose("Thumbnail")

        /** The picture from [com.xvpfoundation.xvp.Media.artwork]. */
        public val Artwork: RequestPurpose = RequestPurpose("Artwork")

        /** The time, or which server to prefer. */
        public val Service: RequestPurpose = RequestPurpose("Service")
    }
}
