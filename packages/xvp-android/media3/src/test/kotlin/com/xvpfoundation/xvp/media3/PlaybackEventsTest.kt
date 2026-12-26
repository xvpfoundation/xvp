package com.xvpfoundation.xvp.media3

import android.graphics.SurfaceTexture
import android.view.Surface
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import com.xvpfoundation.xvp.PauseReason
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/**
 * What an app hears that has been written for ExoPlayer, in the order in which it hears it. The words are those of the
 * documentation of `Player.Listener`.
 */
@RunWith(RobolectricTestRunner::class)
class PlaybackEventsTest {

    @Test
    fun aListThatIsSetWaitsForPrepare() = runTest {
        val stage = Stage(this)
        stage.player.setMediaItems(listOf(item("a"), item("b")))
        assertEquals(listOf("timeline PLAYLIST_CHANGED", "item a PLAYLIST_CHANGED"), stage.news())
        stage.player.play()
        assertEquals(listOf("playWhenReady true USER_REQUEST"), stage.news())
        stage.pass(5.seconds)
        assertEquals(emptyList(), stage.news())
        assertEquals(Player.STATE_IDLE, stage.player.playbackState)
        assertNull(stage.xvp.state.value.media)

        stage.player.prepare()
        assertEquals(listOf("isLoading true", "BUFFERING"), stage.news())
        stage.pass(1.seconds)
        assertEquals(
            listOf("timeline SOURCE_UPDATE", "isLoading false", "READY", "isPlaying true", "video 1920x1080"),
            stage.news(),
        )
        assertEquals(600_000, stage.player.duration)
    }

    @Test
    fun pausingAndPlayingTellsTheWishAndThenWhetherItPlays() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.player.pause()
        assertEquals(listOf("playWhenReady false USER_REQUEST", "isPlaying false"), stage.news())
        stage.pass(1.seconds)
        stage.player.play()
        assertEquals(listOf("playWhenReady true USER_REQUEST", "isPlaying true"), stage.news())
        stage.pass(1.seconds)
        assertEquals(emptyList(), stage.news())
    }

    @Test
    fun aSeekJumpsAtOnceAndLoadsThen() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.player.seekTo(60_000)
        assertEquals(60_000, stage.player.currentPosition)
        assertEquals(
            listOf("SEEK from a 0.9 to a 60.0", "isLoading true", "BUFFERING", "isPlaying false"),
            stage.news(),
        )
        stage.pass(1.seconds)
        assertEquals(listOf("isLoading false", "READY", "isPlaying true"), stage.news())
    }

    @Test
    fun aSeekWithoutMedia3LooksTheSame() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.xvp.seekTo(60.seconds)
        stage.settle()
        assertEquals(
            listOf("SEEK from a 0.9 to a 60.0", "isLoading true", "BUFFERING", "isPlaying false"),
            stage.news(),
        )
        stage.pass(1.seconds)
        assertEquals(listOf("isLoading false", "READY", "isPlaying true"), stage.news())
    }

    @Test
    fun theNextItemIsASeekToo() = runTest {
        val stage = Stage(this)
        stage.open("a", "b")
        stage.player.seekToNext()
        assertEquals(
            listOf(
                "SEEK from a 0.9 to b 0.0",
                "item b SEEK",
                "isLoading true",
                "BUFFERING",
                "isPlaying false",
                "video 0x0",
            ),
            stage.news(),
        )
        assertEquals(1, stage.player.currentMediaItemIndex)
    }

    @Test
    fun theNextItemWithoutMedia3IsASeekToo() = runTest {
        val stage = Stage(this)
        stage.open("a", "b")
        stage.xvp.next()
        stage.settle()
        assertEquals(listOf("SEEK from a 0.9 to b 0.0", "item b SEEK"), stage.news().take(2))
    }

    @Test
    fun whatFollowsByItselfIsAnAutomaticTransition() = runTest {
        val stage = Stage(this)
        stage.open("a", "b")
        stage.player.seekTo(598_000)
        stage.pass(1.seconds)
        stage.news()
        stage.pass(3.seconds)
        val news = stage.news()
        assertEquals("AUTO_TRANSITION from a 600.0 to b 0.0", news.single { "from" in it })
        assertTrue("item b AUTO" in news)
        assertFalse(news.any { it.startsWith("playWhenReady") })
        assertTrue(stage.player.isPlaying)
    }

    @Test
    fun anItemThatRepeatsIsATransitionToItself() = runTest {
        val stage = Stage(this)
        stage.open("a", "b")
        stage.player.repeatMode = Player.REPEAT_MODE_ONE
        assertEquals(listOf("repeat ${Player.REPEAT_MODE_ONE}"), stage.news())
        stage.player.seekTo(598_000)
        stage.pass(1.seconds)
        stage.news()
        stage.pass(3.seconds)
        val news = stage.news()
        assertEquals("AUTO_TRANSITION from a 600.0 to a 0.0", news.single { "from" in it })
        assertTrue("item a REPEAT" in news)
    }

    @Test
    fun theEndKeepsTheWishAndPlayDoesNothingThere() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.player.seekTo(599_000)
        stage.pass(0.5.seconds)
        stage.news()
        stage.pass(2.seconds)
        assertEquals(listOf("ENDED", "isPlaying false"), stage.news())
        assertTrue(stage.player.playWhenReady)
        assertEquals(600_000, stage.player.currentPosition)

        stage.player.pause()
        stage.player.play()
        stage.pass(1.seconds)
        assertEquals(listOf("playWhenReady false USER_REQUEST", "playWhenReady true USER_REQUEST"), stage.news())
        assertEquals(Player.STATE_ENDED, stage.player.playbackState)

        // What the button of Media3 does at the end.
        stage.player.seekToDefaultPosition()
        stage.pass(1.seconds)
        assertTrue(stage.player.isPlaying)
        assertEquals("SEEK from a 600.0 to a 0.0", stage.news().first())
    }

    @Test
    fun aSeekFromTheEndStaysPausedIfNobodyWantsToPlay() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.player.seekTo(599_000)
        stage.pass(3.seconds)
        stage.player.pause()
        stage.player.seekTo(10_000)
        stage.pass(1.seconds)
        assertEquals(Player.STATE_READY, stage.player.playbackState)
        assertEquals(10_000, stage.player.currentPosition)
        assertFalse(stage.player.playWhenReady)
    }

    @Test
    fun anErrorIsToldBeforeThePlayerIsIdle() = runTest {
        val stage = Stage(this)
        stage.open("a")
        val error = XvpException.Network()
        stage.simulation.fail(error)
        stage.settle()
        assertEquals(
            listOf(
                "error ERROR_CODE_IO_NETWORK_CONNECTION_FAILED",
                "failed ERROR_CODE_IO_NETWORK_CONNECTION_FAILED",
                "IDLE",
                "isPlaying false",
            ),
            stage.news().filterNot { it.startsWith("video") },
        )
        assertSame(error, stage.player.playerError?.cause)
        assertTrue(stage.player.playWhenReady)
        assertEquals(900, stage.player.currentPosition)

        // Only this tries again.
        stage.player.play()
        stage.pass(1.seconds)
        assertEquals(Player.STATE_IDLE, stage.player.playbackState)
        stage.player.prepare()
        assertEquals(listOf("error null", "isLoading true", "BUFFERING"), stage.news().take(3))
        stage.pass(1.seconds)
        assertTrue(stage.player.isPlaying)
        assertTrue(stage.player.currentPosition in 1_500..2_000)
    }

    @Test
    fun aSeekAfterAnErrorWaitsForPrepare() = runTest {
        val stage = Stage(this)
        stage.open("a", "b")
        stage.simulation.fail(XvpException.Damaged())
        stage.settle()
        stage.news()
        stage.player.seekTo(1, 30_000)
        assertEquals(listOf("SEEK from a 0.9 to b 30.0", "item b SEEK", "video 0x0"), stage.news())
        stage.pass(1.seconds)
        assertEquals(PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED, stage.player.playerError?.errorCode)
        stage.player.prepare()
        stage.pass(1.seconds)
        assertEquals("b", stage.player.currentMediaItem?.mediaId)
        assertTrue(stage.player.currentPosition in 30_500..31_000)
        assertNull(stage.player.playerError)
    }

    @Test
    fun aCallHoldsPlaybackAndEndsNoWish() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.simulation.interrupt()
        stage.settle()
        assertEquals(listOf("suppression 1", "isPlaying false"), stage.news())
        assertTrue(stage.player.playWhenReady)
        stage.simulation.endInterruption()
        stage.settle()
        assertEquals(listOf("suppression 0", "isPlaying true"), stage.news())
    }

    @Test
    fun headphonesThatAreGoneAreTheReason() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.simulation.unplugHeadphones()
        stage.settle()
        assertEquals(listOf("playWhenReady false AUDIO_BECOMING_NOISY", "isPlaying false"), stage.news())
    }

    @Test
    fun aStallBuffersAndGoesOn() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.simulation.stall()
        stage.pass(15.seconds)
        assertEquals(listOf("isLoading true", "BUFFERING", "isPlaying false"), stage.news())
        stage.simulation.recover()
        stage.pass(1.seconds)
        assertEquals(listOf("isLoading false", "READY", "isPlaying true"), stage.news())
    }

    @Test
    fun stopKeepsTheListAndThePlace() = runTest {
        val stage = Stage(this)
        stage.open("a", "b")
        stage.player.stop()
        assertEquals(listOf("IDLE", "isPlaying false", "video 0x0"), stage.news())
        stage.pass(1.minutes, step = 1.seconds)
        assertEquals(900, stage.player.currentPosition)
        assertEquals(600_000, stage.player.duration)
        assertEquals(2, stage.player.mediaItemCount)
        assertNull(stage.xvp.state.value.media)

        stage.player.prepare()
        assertEquals(listOf("isLoading true", "BUFFERING"), stage.news())
        stage.pass(1.seconds)
        assertTrue(stage.player.isPlaying)
        assertTrue(stage.player.currentPosition in 1_500..2_000)
    }

    @Test
    fun aPauseOfAnotherAppIsALossOfTheSound() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.simulation.interrupt(PauseReason.NotAllowed)
        stage.settle()
        val reason = stage.player.playbackSuppressionReason
        assertEquals(Player.PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS, reason)
        assertTrue(stage.player.playWhenReady)
        stage.simulation.endInterruption()
        stage.settle()
        val _ = stage.news()
        stage.simulation.loseAudioFocus()
        stage.settle()
        assertEquals(listOf("playWhenReady false AUDIO_FOCUS_LOSS", "isPlaying false"), stage.news())
    }

    @Test
    fun aPauseOfThePlayerItselfCountsAlsoAtTheEnd() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.pass(11.minutes)
        assertEquals(Player.STATE_ENDED, stage.player.playbackState)
        assertTrue(stage.player.playWhenReady)
        stage.xvp.pause()
        stage.player.seekTo(60_000)
        stage.pass(1.seconds)
        assertFalse(stage.player.playWhenReady)
        assertEquals(60_000, stage.player.currentPosition)
    }

    @Test
    fun aStepToTheNextItemIsNoEndOfThisOneHoweverLateItComes() = runTest {
        val stage = Stage(this) { SimulatedMedia(duration = 5.seconds) }
        stage.open("a", "b", "c")
        stage.player.seekTo(4_800)
        stage.pass(100.milliseconds)
        stage.news()
        stage.player.seekToNextMediaItem()
        assertEquals("item b SEEK", stage.news().first { it.startsWith("item") })
        stage.pass(4.seconds + 700.milliseconds)
        stage.news()
        // The same with the player itself.
        stage.xvp.next()
        stage.settle()
        assertEquals("item c SEEK", stage.news().first { it.startsWith("item") })
    }

    @Test
    fun anItemThatIsSkippedBecauseItFailsWasNoSeek() = runTest {
        val stage = Stage(this) { SimulatedMedia(error = XvpException.Damaged().takeIf { _ -> it.id == "b" }) }
        stage.xvp.updatePreferences { it.copy(skipsFailedItems = true) }
        stage.open("a", "b", "c")
        stage.xvp.seekTo(9.minutes + 59.seconds)
        stage.settle()
        stage.news()
        stage.pass(3.seconds)
        val news = stage.news().filter { it.startsWith("item") }
        assertEquals(listOf("item b AUTO", "item c AUTO"), news)
    }

    @Test
    fun aSeekThatIsOverBeforeAnybodyLooksBringsAPictureToo() = runTest {
        val stage = Stage(this)
        stage.player.setVideoSurface(Surface(SurfaceTexture(false)))
        stage.open("a")
        var pictures = 0
        val listener =
            object : Player.Listener {
                override fun onRenderedFirstFrame() {
                    pictures++
                }
            }
        stage.player.addListener(listener)
        stage.pass(1.seconds)
        assertEquals(0, pictures)
        // The looper is busy for as long as it takes.
        stage.xvp.seekTo(1.minutes)
        testScheduler.advanceTimeBy(1.seconds)
        testScheduler.runCurrent()
        assertFalse(stage.xvp.state.value.isSeeking)
        stage.settle()
        assertEquals(1, pictures)
    }

    @Test
    fun theWishAtTheEndIsOneForBothPlayers() = runTest {
        val stage = Stage(this) { SimulatedMedia(duration = 5.seconds) }
        stage.open("a", "b")
        stage.pass(10.seconds)
        assertEquals(Player.STATE_ENDED, stage.player.playbackState)
        assertTrue(stage.player.playWhenReady)

        stage.xvp.pause()
        stage.settle()
        assertFalse(stage.player.playWhenReady)
        // In Media3 this is a wish, and in XVP it begins again.
        stage.player.play()
        stage.pass(1.seconds)
        assertEquals(Player.STATE_ENDED, stage.player.playbackState)
        assertTrue(stage.player.playWhenReady)
        stage.xvp.play()
        stage.pass(1.seconds)
        assertTrue(stage.player.isPlaying)
        assertEquals(0, stage.player.currentMediaItemIndex)
    }

    @Test
    fun theWishAfterAFailureIsOneForBothPlayers() = runTest {
        val stage = Stage(this)
        stage.open("a", plays = false)
        stage.simulation.fail(XvpException.Network())
        stage.settle()
        stage.player.play()
        stage.xvp.pause()
        stage.settle()
        assertFalse(stage.player.playWhenReady)
        stage.player.play()
        stage.pass(1.seconds)
        assertEquals(Player.STATE_IDLE, stage.player.playbackState)
        // XVP tries again with it.
        stage.xvp.play()
        stage.pass(1.seconds)
        assertTrue(stage.player.isPlaying)
        assertNull(stage.player.playerError)
    }
}
