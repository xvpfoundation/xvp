package com.xvpfoundation.xvp.media3

import android.graphics.SurfaceTexture
import android.os.Handler
import android.os.HandlerThread
import android.view.Surface
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.Timeline
import com.xvpfoundation.xvp.Ad
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.concurrent.thread
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Live streams, clips, ads and surfaces, and an app that does what it must not. */
@RunWith(RobolectricTestRunner::class)
class LimitsTest {

    private val Player.window: Timeline.Window
        get() = currentTimeline.getWindow(currentMediaItemIndex, Timeline.Window())

    @Test
    fun aLiveStreamHasAWindowThatMoves() = runTest {
        val stage = Stage(this) { SimulatedMedia(duration = null) }
        stage.open("live")
        val player = stage.player
        assertTrue(player.isCurrentMediaItemLive)
        assertTrue(player.isCurrentMediaItemDynamic)
        assertEquals(30.minutes.inWholeMilliseconds, player.duration)
        val fromLive = player.window.defaultPositionMs - player.currentPosition
        assertTrue(fromLive in -1_000..2_000, "$fromLive")
        stage.pass(10.seconds)
        val news = stage.news()
        assertTrue(news.isNotEmpty() && news.all { it == "timeline SOURCE_UPDATE" }, "$news")

        player.seekTo(60_000)
        assertEquals(60_000, player.currentPosition)
        stage.pass(1.seconds)
        player.seekToDefaultPosition()
        stage.pass(1.seconds)
        assertTrue(player.window.defaultPositionMs - player.currentPosition < 3_000)

        // The button for the next item goes there as well if there is none.
        player.seekTo(60_000)
        stage.pass(1.seconds)
        assertTrue(player.isCommandAvailable(Player.COMMAND_SEEK_TO_NEXT))
        player.seekToNext()
        stage.pass(1.seconds)
        assertTrue(player.window.defaultPositionMs - player.currentPosition < 3_000)
    }

    @Test
    fun aClipBeginsAtZeroAndIsAsLongAsItself() = runTest {
        val clip = MediaItem.ClippingConfiguration.Builder().setStartPositionMs(60_000).setEndPositionMs(90_000).build()
        val stage = Stage(this)
        stage.player.setMediaItem(item("a").buildUpon().setClippingConfiguration(clip).build())
        assertEquals(30_000, stage.player.duration)
        stage.player.prepare()
        stage.pass(1.seconds)
        assertEquals(0, stage.player.currentPosition)
        assertEquals(30_000, stage.player.duration)
        stage.player.seekTo(10_000)
        assertEquals(70.seconds, stage.xvp.position())
        assertEquals(10_000, stage.player.currentPosition)
        assertEquals(60_000, stage.player.window.positionInFirstPeriodMs)
        stage.pass(1.seconds)
        stage.player.stop()
        stage.player.prepare()
        assertEquals(70.seconds, stage.xvp.position())
    }

    @Test
    fun anAdTakesTheSeeksAwayUntilItIsOver() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.simulation.showAd(Ad("ad-1", index = 1, count = 2, duration = 15.seconds))
        stage.pass(1.seconds)
        assertTrue(stage.player.isPlayingAd)
        assertEquals(1, stage.player.currentAdIndexInAdGroup)
        assertEquals(15_000, stage.player.duration)
        assertFalse(stage.player.isCommandAvailable(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM))
        assertTrue(stage.news().any { it.startsWith("AUTO_TRANSITION from a") && "ad 1" in it })
        // A server that cannot count.
        stage.simulation.showAd(Ad("ad-2", index = 2, count = 1, duration = 15.seconds))
        stage.pass(1.seconds)
        assertEquals(2, stage.player.currentAdIndexInAdGroup)
        stage.simulation.showAd(null)
        stage.pass(1.seconds)
        assertFalse(stage.player.isPlayingAd)
        assertTrue(stage.player.isCommandAvailable(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM))
        assertEquals(600_000, stage.player.duration)
    }

    @Test
    fun silenceKeepsTheVolume() = runTest {
        val stage = Stage(this)
        stage.player.volume = 0.5f
        stage.player.mute()
        assertEquals(0f, stage.player.volume)
        assertTrue(stage.xvp.state.value.isMuted)
        assertEquals(0.5f, stage.xvp.state.value.volume)
        stage.player.unmute()
        assertEquals(0.5f, stage.player.volume)
        assertFalse(stage.xvp.state.value.isMuted)
        stage.player.volume = 0f
        assertEquals(0f, stage.xvp.state.value.volume)
        assertFalse(stage.xvp.state.value.isMuted)
        stage.player.setPlaybackSpeed(1.5f)
        assertEquals(1.5f, stage.xvp.state.value.speed)
        stage.player.setPlaybackSpeed(100f)
        assertEquals(stage.xvp.state.value.speed, stage.player.playbackParameters.speed)
    }

    @Test
    fun aSurfaceComesAndGoes() = runTest {
        val stage = Stage(this)
        stage.open("a")
        val texture = SurfaceTexture(0)
        val surface = Surface(texture)
        stage.player.setVideoSurface(surface)
        assertEquals(C.LENGTH_UNSET, stage.player.surfaceSize.width)
        stage.pass(1.seconds)
        stage.player.clearVideoSurface(Surface(texture))
        assertEquals(C.LENGTH_UNSET, stage.player.surfaceSize.width)
        stage.player.clearVideoSurface(surface)
        assertEquals(0, stage.player.surfaceSize.width)
        stage.player.release()
    }

    @Test
    fun anotherThreadGetsAnErrorAtOnce() = runTest {
        val stage = Stage(this)
        var error: Throwable? = null
        thread { error = runCatching { stage.player.play() }.exceptionOrNull() }.join()
        assertIs<IllegalStateException>(error)
        assertFalse(stage.xvp.state.value.isPlaying)
    }

    @Test
    fun aPlayerCanLiveOnAThreadOfTheApp() = runTest {
        val simulation = PlayerSimulation(this)
        val thread = HandlerThread("media").apply { start() }
        val player = simulation.player.asMedia3Player(thread.looper)
        assertFailsWith<IllegalStateException> { player.prepare() }
        fun there(block: () -> Unit) {
            val answer = java.util.concurrent.FutureTask(block, Unit)
            assertTrue(Handler(thread.looper).post(answer))
            answer.get(10, java.util.concurrent.TimeUnit.SECONDS)
        }
        there {
            player.setMediaItem(item("a"))
            player.prepare()
            player.release()
        }
        assertEquals("a", simulation.player.state.value.media?.id)
        thread.quitSafely()
    }

    @Test
    fun releaseLeavesThePlayerToTheApp() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.player.release()
        stage.pass(2.seconds)
        assertTrue(stage.xvp.state.value.isPlaying)
        val position = stage.player.currentPosition
        assertEquals(Player.STATE_IDLE, stage.player.playbackState)
        // As with every player of Media3, this does nothing.
        stage.player.pause()
        stage.player.seekTo(0)
        stage.player.setMediaItem(item("b"))
        stage.pass(1.seconds)
        assertEquals(position, stage.player.currentPosition)
        assertTrue(stage.xvp.state.value.isPlaying)
        assertEquals("a", stage.xvp.state.value.media?.id)
        // Another one can take its place.
        val next = stage.xvp.asMedia3Player()
        assertEquals("a", next.currentMediaItem?.mediaId)
        assertTrue(next.isPlaying)
        next.release()
    }

    @Test
    fun aClosedPlayerIsEmptyAndOpensNothing() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.xvp.close()
        stage.settle()
        assertEquals(Player.STATE_IDLE, stage.player.playbackState)
        assertEquals(0, stage.player.mediaItemCount)
        assertNull(stage.player.playerError)
        stage.news()

        stage.player.setMediaItem(item("b"))
        stage.player.prepare()
        assertEquals(PlaybackException.ERROR_CODE_FAILED_RUNTIME_CHECK, stage.player.playerError?.errorCode)
        assertTrue("failed ERROR_CODE_FAILED_RUNTIME_CHECK" in stage.news())
        stage.player.play()
        stage.player.stop()
        stage.player.release()
    }

    @Test
    fun aPlayerThatIsClosedBeforeIsNoProblem() = runTest {
        val player = PlayerSimulation(this).player
        player.close()
        val media3 = player.asMedia3Player()
        assertEquals(Player.STATE_IDLE, media3.playbackState)
        media3.play()
        media3.seekTo(1_000)
        media3.release()
        assertNull(player.state.value.media)
        assertEquals(Media("a").id, item("a").toMedia().id)
    }
}
