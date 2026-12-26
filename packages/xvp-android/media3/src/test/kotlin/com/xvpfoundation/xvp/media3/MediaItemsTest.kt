package com.xvpfoundation.xvp.media3

import android.net.Uri
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.SubtitleFile
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class MediaItemsTest {

    private val subtitles =
        MediaItem.SubtitleConfiguration.Builder(Uri.parse("https://example.com/de.vtt"))
            .setLanguage("de")
            .setLabel("Deutsch")
            .setSelectionFlags(C.SELECTION_FLAG_FORCED)
            .setRoleFlags(C.ROLE_FLAG_CAPTION)
            .build()

    private val described: MediaItem =
        MediaItem.Builder()
            .setMediaId("film")
            .setUri("https://example.com/film.mpd")
            .setMimeType("application/dash+xml")
            .setSubtitleConfigurations(listOf(subtitles))
            .setMediaMetadata(
                MediaMetadata.Builder()
                    .setTitle("Film")
                    .setArtist("Somebody")
                    .setAlbumTitle("Trilogy")
                    .setArtworkUri(Uri.parse("https://example.com/film.jpg"))
                    .build()
            )
            .setClippingConfiguration(
                MediaItem.ClippingConfiguration.Builder().setStartPositionMs(5_000).setEndPositionMs(20_000).build()
            )
            .build()

    private val media =
        Media(
            uri = "https://example.com/film.mpd",
            id = "film",
            title = "Film",
            artist = "Somebody",
            album = "Trilogy",
            artwork = "https://example.com/film.jpg",
            clip = 5.seconds..20.seconds,
            subtitles =
                listOf(SubtitleFile("https://example.com/de.vtt", "de", "Deutsch", isForced = true, isCaptions = true)),
            mimeType = "application/dash+xml",
        )

    @Test
    fun whatAnAppHasDescribedIsTheSameForXvp() {
        assertEquals(media, described.toMedia())
    }

    @Test
    fun whatAnAppHasOpenedWithoutMedia3IsTheSameForMedia3() {
        assertEquals(described, media.mediaItem())
        assertEquals(MediaItem.Builder().setMediaId("a").setUri("a").build(), Media("a").mediaItem())
    }

    @Test
    fun anItemWithoutAnIdIsNamedByItsAddress() {
        val media = MediaItem.fromUri("https://example.com/a.mp4").toMedia()
        assertEquals(Media("https://example.com/a.mp4"), media)
    }

    @Test
    fun aClipWithoutAnEndGoesOnToTheEnd() {
        val clip = MediaItem.ClippingConfiguration.Builder().setStartPositionMs(5_000).build()
        val item = MediaItem.Builder().setUri("a").setClippingConfiguration(clip).build()
        assertEquals(5.seconds..Duration.INFINITE, item.toMedia().clip)
        assertEquals(clip, Media("a", clip = 5.seconds..Duration.INFINITE).mediaItem().clippingConfiguration)
    }

    @Test
    fun aRequestOfAnotherAppNamesWhatItWants() {
        val request = MediaItem.RequestMetadata.Builder().setMediaUri(Uri.parse("content://songs/1")).build()
        assertEquals("content://songs/1", MediaItem.Builder().setRequestMetadata(request).build().toMedia().uri)
        assertEquals("song-1", MediaItem.Builder().setMediaId("song-1").build().toMedia().uri)
    }
}
