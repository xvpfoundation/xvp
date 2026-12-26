@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.SubtitleFile
import kotlin.time.Duration
import kotlin.time.Duration.Companion.microseconds

internal fun MediaItem.media(): Media {
    // A controller in another app sends no local configuration, but may say what it wants in the request.
    val uri = (localConfiguration?.uri ?: requestMetadata.mediaUri)?.toString() ?: mediaId
    return Media(
        uri = uri,
        id = mediaId.ifEmpty { uri },
        title = (mediaMetadata.title ?: mediaMetadata.displayTitle)?.toString(),
        artist = (mediaMetadata.artist ?: mediaMetadata.albumArtist)?.toString(),
        album = mediaMetadata.albumTitle?.toString(),
        artwork = mediaMetadata.artworkUri?.toString(),
        clip = clippingConfiguration.clip(),
        subtitles = localConfiguration?.subtitleConfigurations.orEmpty().map { it.file() },
        mimeType = localConfiguration?.mimeType,
    )
}

private fun MediaItem.ClippingConfiguration.clip(): ClosedRange<Duration>? {
    val end = if (endPositionUs == C.TIME_END_OF_SOURCE) Duration.INFINITE else endPositionUs.microseconds
    return if (startPositionUs == 0L && end.isInfinite()) null else startPositionUs.microseconds..end
}

private fun MediaItem.SubtitleConfiguration.file() =
    SubtitleFile(
        uri = uri.toString(),
        language = language,
        label = label,
        isForced = selectionFlags has C.SELECTION_FLAG_FORCED,
        isCaptions = roleFlags has CAPTION_ROLES,
    )

/** For an item that the app opened without Media3. */
internal fun Media.mediaItem(): MediaItem =
    MediaItem.Builder()
        .setMediaId(id)
        .setUri(uri)
        .setMimeType(mimeType)
        .setMediaMetadata(titles())
        .setClippingConfiguration(clip.clippingConfiguration())
        .setSubtitleConfigurations(subtitles.map { it.configuration() })
        .build()

private fun Media.titles(): MediaMetadata =
    MediaMetadata.Builder()
        .setTitle(title)
        .setArtist(artist)
        .setAlbumTitle(album)
        .setArtworkUri(artwork?.let(Uri::parse))
        .build()

private fun ClosedRange<Duration>?.clippingConfiguration(): MediaItem.ClippingConfiguration {
    if (this == null) return MediaItem.ClippingConfiguration.UNSET
    val end = if (endInclusive.isInfinite()) C.TIME_END_OF_SOURCE else endInclusive.inWholeMicroseconds
    return MediaItem.ClippingConfiguration.Builder()
        .setStartPositionUs(start.inWholeMicroseconds)
        .setEndPositionUs(end)
        .build()
}

private fun SubtitleFile.configuration() =
    MediaItem.SubtitleConfiguration.Builder(Uri.parse(uri))
        .setLanguage(language)
        .setLabel(label)
        .setSelectionFlags(if (isForced) C.SELECTION_FLAG_FORCED else 0)
        .setRoleFlags(if (isCaptions) C.ROLE_FLAG_CAPTION else 0)
        .build()

/** Media3 has several words for subtitles that also say what can be heard. */
internal const val CAPTION_ROLES: Int = C.ROLE_FLAG_CAPTION or C.ROLE_FLAG_DESCRIBES_MUSIC_AND_SOUND

/** Whether one of these flags is set. */
internal infix fun Int.has(flags: Int): Boolean = this and flags != 0
