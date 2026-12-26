@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import android.graphics.Bitmap
import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.Metadata
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The titles and the cover of the item that plays. What the app has said counts more than what the file says. */
internal class Titles(
    private val scope: CoroutineScope,
    private val background: CoroutineDispatcher,
    private val onChange: () -> Unit,
) {
    private var item: MediaItem? = null
    private var metadata: Metadata? = null
    private var titles = MediaMetadata.EMPTY

    private var cover: Bitmap? = null
    private var coverData: ByteArray? = null
    private var work: Job? = null

    fun of(item: MediaItem, metadata: Metadata): MediaMetadata {
        if (item !== this.item || metadata !== this.metadata) {
            this.item = item
            this.metadata = metadata
            take(metadata.artwork)
            titles = combined(item, metadata, coverData)
        }
        return titles
    }

    /** Media3 wants the bytes of a picture, and making them takes too long for the thread of the app. */
    private fun take(cover: Bitmap?) {
        if (cover === this.cover) return
        this.cover = cover
        coverData = null
        work?.cancel()
        work =
            cover?.let {
                scope.launch {
                    coverData = withContext(background) { it.compressed() }
                    metadata = null
                    onChange()
                }
            }
    }
}

private fun combined(item: MediaItem, metadata: Metadata, cover: ByteArray?): MediaMetadata {
    val song = metadata.tags["StreamTitle"]?.takeIf { it.isNotBlank() }
    val titles =
        MediaMetadata.Builder()
            // As with ExoPlayer, a radio shows what it plays.
            .setTitle(song ?: metadata.title)
            .setStation(metadata.title.takeIf { song != null })
            .setArtist(metadata.artist)
            .setAlbumTitle(metadata.album)
            .setAlbumArtist(metadata.tags["album_artist"])
            .setGenre(metadata.tags["genre"])
            .setComposer(metadata.tags["composer"])
            .populate(item.mediaMetadata)
    if (item.mediaMetadata.artworkData == null) titles.setArtworkData(cover, MediaMetadata.PICTURE_TYPE_FRONT_COVER)
    return titles.build()
}

/** Small enough for every session and notification, which get it through a pipe that takes no megabyte. */
private fun Bitmap.compressed(): ByteArray {
    val software = if (config == Bitmap.Config.HARDWARE) copy(Bitmap.Config.ARGB_8888, false) else this
    val factor = MAX_COVER.toFloat() / maxOf(width, height)
    val small =
        if (factor >= 1) software
        else {
            val size = maxOf(1, (width * factor).toInt()) to maxOf(1, (height * factor).toInt())
            Bitmap.createScaledBitmap(software, size.first, size.second, true)
        }
    val format = if (hasAlpha()) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG
    val bytes = ByteArrayOutputStream()
    val _ = small.compress(format, COVER_QUALITY, bytes)
    return bytes.toByteArray()
}

/** Pixels on the longer side. */
private const val MAX_COVER = 512

private const val COVER_QUALITY = 90
