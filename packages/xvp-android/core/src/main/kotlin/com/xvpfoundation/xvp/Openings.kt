package com.xvpfoundation.xvp

import java.util.UUID
import kotlin.time.Duration

/**
 * How the engine begins with this media.
 *
 * @param item names it from now on
 * @param start null for where the media wants to start
 */
internal fun Media.opening(item: Int, start: Duration?): Opening =
    Opening(
        item = item,
        address = uri,
        backups = backups,
        kind = kind(mimeType),
        // A clip that ends before it begins is over at once.
        start = if (clip == null) start else maxOf(clip.start, minOf(start ?: clip.start, clip.endInclusive)),
        end = clip?.endInclusive?.takeIf { it.isFinite() },
        clientData =
            cmcd?.run { ClientData(contentId, session = sessionId ?: UUID.randomUUID().toString(), inHeaders) },
        playsAds = playsAds,
        embeddedFonts = embeddedFonts,
        scripts = subtitles.map { it.script() },
    )

internal fun SubtitleFile.script(): Opening.Script = Opening.Script(uri, label, language, isForced, isCaptions)

/** Whether the engine can go on with [other], which has the same ID. If not, it has to open that anew. */
internal fun Media.goesOnAs(other: Media): Boolean =
    clip == other.clip &&
        playsAds == other.playsAds &&
        embeddedFonts == other.embeddedFonts &&
        // An address can carry a new token, but another file would be another place in the offer.
        subtitles.size == other.subtitles.size &&
        subtitles.zip(other.subtitles).all { (mine, others) ->
            mine.language == others.language &&
                mine.label == others.label &&
                mine.isForced == others.isForced &&
                mine.isCaptions == others.isCaptions
        }

/** What the MIME type says. Rust looks for itself if that is nothing. */
private fun kind(mimeType: String?): Opening.Kind {
    val type = mimeType?.substringBefore(';')?.trim()?.lowercase()
    return when {
        type == null -> Opening.Kind.Unknown
        type in STREAMS -> Opening.Kind.Stream
        type.startsWith("video/") || type.startsWith("audio/") -> Opening.Kind.Film
        else -> Opening.Kind.Unknown
    }
}

private val STREAMS =
    setOf(
        "application/x-mpegurl",
        "application/vnd.apple.mpegurl",
        "audio/mpegurl",
        "audio/x-mpegurl",
        "application/dash+xml",
        "application/vnd.ms-sstr+xml",
    )
