package com.xvpfoundation.xvp.media3

import android.graphics.Bitmap
import androidx.media3.common.C
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.session.MediaController
import androidx.media3.session.MediaSession
import com.google.common.util.concurrent.ListenableFuture
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.Metadata
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

/**
 * The way to a notification, the lock screen, a headset and a car: a session on the player, and a controller somewhere.
 */
@RunWith(RobolectricTestRunner::class)
class SessionTest {

    private class Remote(scope: TestScope, catalog: (Media) -> SimulatedMedia = { SimulatedMedia() }) {
        val stage = Stage(scope, catalog)
        val session = MediaSession.Builder(RuntimeEnvironment.getApplication(), stage.player).build()
        val controller: MediaController

        init {
            val future = MediaController.Builder(RuntimeEnvironment.getApplication(), session.token).buildAsync()
            controller = await(future)
        }

        fun <T> await(future: ListenableFuture<T>): T {
            repeat(200) { if (!future.isDone) stage.pass(10.milliseconds) }
            return future.get()
        }

        fun close() {
            controller.release()
            session.release()
            stage.settle()
        }
    }

    private fun remote(catalog: (Media) -> SimulatedMedia = { SimulatedMedia() }, block: suspend Remote.() -> Unit) =
        runTest {
            val remote = Remote(this, catalog)
            try {
                remote.block()
            } finally {
                remote.close()
            }
        }

    @Test
    fun aControllerOpensAndPlays() = remote {
        controller.setMediaItems(listOf(item("a"), item("b")))
        controller.prepare()
        controller.play()
        stage.pass(2.seconds)
        assertTrue(controller.isPlaying)
        assertEquals(Player.STATE_READY, controller.playbackState)
        assertEquals("a", controller.currentMediaItem?.mediaId)
        assertEquals(2, controller.mediaItemCount)
        assertEquals(600_000, controller.duration)
        assertTrue(controller.currentPosition in 1_700..2_000, "${controller.currentPosition}")
        assertTrue(controller.bufferedPosition > controller.currentPosition)
        assertEquals("https://example.com/a.mp4", stage.xvp.state.value.media?.uri)
    }

    @Test
    fun aControllerSeeksAndGoesOn() = remote {
        stage.open("a", "b")
        controller.seekTo(60_000)
        stage.pass(1.seconds)
        assertTrue(controller.currentPosition in 60_700..61_000, "${controller.currentPosition}")
        controller.seekToNext()
        stage.pass(1.seconds)
        assertEquals("b", controller.currentMediaItem?.mediaId)
        assertFalse(controller.isCommandAvailable(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM))
        controller.pause()
        stage.pass(1.seconds)
        assertFalse(controller.isPlaying)
        assertFalse(stage.xvp.state.value.isPlaying)
    }

    /** A button to play calls `prepare` first if nothing is open. */
    @Test
    fun aControllerThatStopsAndPlaysKeepsBothOrders() = remote {
        val letters = ('a'..'p').map { "$it" }
        stage.open(*letters.toTypedArray())
        controller.shuffleModeEnabled = true
        stage.pass(1.seconds)
        val mixed = controller.ids
        assertNotEquals(letters, mixed)
        controller.stop()
        controller.play()
        stage.pass(1.seconds)
        assertTrue(controller.isPlaying)
        assertEquals(mixed, controller.ids)
        assertEquals(mixed, stage.player.ids)
        controller.shuffleModeEnabled = false
        stage.pass(1.seconds)
        assertEquals(letters, controller.ids)
    }

    @Test
    fun whatTheAppDoesWithoutMedia3ReachesAController() = remote {
        stage.xvp.play(Media("https://example.com/c.mp4", id = "c", title = "A film", artist = "Somebody"))
        stage.pass(1.seconds)
        assertTrue(controller.isPlaying)
        assertEquals("c", controller.currentMediaItem?.mediaId)
        assertEquals("A film", controller.mediaMetadata.title)
        assertEquals("Somebody", controller.mediaMetadata.artist)
        stage.xvp.setSpeed(2f)
        stage.xvp.setMuted(true)
        stage.pass(1.seconds)
        assertEquals(2f, controller.playbackParameters.speed)
        assertEquals(0f, controller.volume)
        stage.xvp.stop()
        stage.pass(1.seconds)
        assertEquals(Player.STATE_IDLE, controller.playbackState)
        assertEquals(0, controller.mediaItemCount)
    }

    @Test
    fun aControllerChoosesATrack() {
        val german = Track.Audio("1", mimeType = "audio/mp4a-latm", language = "de")
        val english = Track.Audio("2", mimeType = "audio/mp4a-latm", language = "en")
        val tracks = Tracks(audio = listOf(german, english), currentAudio = german)
        remote({ SimulatedMedia(tracks = tracks) }) {
            stage.open("a")
            stage.pass(1.seconds)
            val group = controller.currentTracks.groups.single { it.getTrackFormat(0).language == "en" }
            assertFalse(group.isSelected)
            controller.trackSelectionParameters =
                controller.trackSelectionParameters
                    .buildUpon()
                    .setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, 0))
                    .build()
            stage.pass(1.seconds)
            assertEquals(english, stage.xvp.state.value.tracks.currentAudio)
            assertTrue(controller.currentTracks.groups.single { it.getTrackFormat(0).language == "en" }.isSelected)
        }
    }

    @Test
    fun theCoverOfAFileReachesAController() {
        val cover = Bitmap.createBitmap(2000, 1000, Bitmap.Config.ARGB_8888).apply { setHasAlpha(false) }
        remote({ SimulatedMedia(metadata = Metadata(title = "From the file", artwork = cover)) }) {
            stage.open("a")
            stage.pass(1.seconds)
            assertEquals("From the file", controller.mediaMetadata.title)
            val data = assertNotNull(controller.mediaMetadata.artworkData)
            assertTrue(data.size in 1..100_000)
        }
    }

    @Test
    fun anErrorReachesAController() = remote {
        stage.open("a")
        stage.simulation.fail(XvpException.Http(404))
        stage.pass(1.seconds)
        assertEquals(PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS, controller.playerError?.errorCode)
        assertEquals(Player.STATE_IDLE, controller.playbackState)
    }

    @Test
    fun aControllerChangesTheListWhileItPlays() = remote {
        stage.open("a", "b")
        controller.addMediaItem(1, item("c"))
        controller.removeMediaItem(2)
        val titles = MediaMetadata.Builder().setTitle("D").build()
        controller.addMediaItem(item("d").buildUpon().setMediaMetadata(titles).build())
        stage.pass(1.seconds)
        assertEquals(listOf("a", "c", "d"), stage.xvp.state.value.queue.items.map { it.id })
        assertEquals(listOf("a", "c", "d"), List(controller.mediaItemCount) { controller.getMediaItemAt(it).mediaId })
        assertTrue(controller.isPlaying)
        assertTrue(controller.currentPosition > 1_500)
        assertEquals(C.INDEX_UNSET, controller.previousMediaItemIndex)
    }
}
