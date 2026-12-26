package com.xvpfoundation.xvp.session

import android.content.Intent
import android.graphics.Bitmap
import android.media.MediaMetadata
import android.media.session.PlaybackState
import android.os.Bundle
import android.os.Looper
import android.os.SystemClock
import android.view.KeyEvent
import com.xvpfoundation.xvp.Ad
import com.xvpfoundation.xvp.Metadata
import com.xvpfoundation.xvp.PauseReason
import com.xvpfoundation.xvp.Repeat
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadow.api.Shadow

/** What controllers see, and what they can do. */
@RunWith(RobolectricTestRunner::class)
@Config(shadows = [SeenSession::class])
class SessionTest {
    @Test
    fun aControllerSeesWhatThePlayerDoes() = stage {
        assertEquals(PlaybackState.STATE_NONE, state.state)
        assertFalse(seen.isListening)
        player.play(item("a"))
        settle()
        assertEquals(PlaybackState.STATE_BUFFERING, state.state)
        pass(1.seconds)
        assertEquals(PlaybackState.STATE_PLAYING, state.state)
        assertEquals(1f, state.playbackSpeed)
        assertTrue(seen.isListening)
        player.pause()
        settle()
        assertEquals(PlaybackState.STATE_PAUSED, state.state)
        assertEquals(0f, state.playbackSpeed)
        simulation.fail(XvpException.Network())
        settle()
        assertEquals(PlaybackState.STATE_ERROR, state.state)
        assertEquals(XvpException.Network().userMessage(app), state.errorMessage)
        player.stop()
        settle()
        assertEquals(PlaybackState.STATE_NONE, state.state)
        assertFalse(seen.isListening)
    }

    /** A headset that starts the app sends its button at once, and Android drops it if there is no state yet. */
    @Test
    fun aNewSessionIsReadyForAButton() = stage {
        session.close()
        settle()
        PlaybackSession(app, player).use { new ->
            shadowOf(Looper.getMainLooper()).runOneTask()
            assertEquals(PlaybackState.STATE_NONE, Shadow.extract<SeenSession>(new.platform).states.single().state)
        }
    }

    @Test
    fun withoutAnItemThereAreNoButtons() = stage(buttons = listOf(SessionButton.seekBack())) {
        assertEquals(0, state.customActions.size)
        play("a")
        assertEquals(1, state.customActions.size)
    }

    @Test
    fun thePositionIsSentOnlyAtAJump() = stage {
        play("a")
        val sent = seen.states.size
        pass(1.minutes)
        assertEquals(sent, seen.states.size)
        player.seekTo(5.minutes)
        pass(1.seconds)
        assertTrue(seen.states.size in sent + 1..sent + 2, "${seen.states.size - sent} for one seek")
        assertEquals(300, state.position / 1000)
        player.setSpeed(2f)
        settle()
        assertEquals(2f, state.playbackSpeed)
        assertEquals(301, (state.position + 500) / 1000)
    }

    /** The engine goes back by itself, and nobody asks for that. */
    @Test
    fun aPartThatRepeatsStaysInItsBounds() = stage {
        play("a")
        player.setRepeatedRange(10.seconds..12.seconds)
        player.seekTo(10.seconds)
        pass(1.seconds)
        val sent = seen.states.size
        repeat(20) {
            pass(0.9.seconds, step = 10.milliseconds)
            // As a controller counts it.
            val place = state.position + SystemClock.elapsedRealtime() - state.lastPositionUpdateTime
            assertTrue(place in 9_900..12_150, "The bar is at $place, the player at ${player.position()}")
        }
        assertTrue(seen.states.size - sent in 8..10, "${seen.states.size - sent} for 9 rounds")
        player.setRepeatedRange(null)
        settle()
        val last = seen.states.size
        pass(10.seconds)
        assertEquals(last, seen.states.size)
    }

    /** Android itself would only say "play" to a player that loads. */
    @Test
    fun theOneButtonOfAHeadsetStopsWhatStillLoads() = stage {
        fun press(code: Int) =
            session.commands.onMediaButtonEvent(
                Intent(Intent.ACTION_MEDIA_BUTTON)
                    .putExtra(Intent.EXTRA_KEY_EVENT, KeyEvent(KeyEvent.ACTION_DOWN, code))
            )
        for (code in listOf(KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_HEADSETHOOK)) {
            player.play(item("$code"))
            assertTrue(player.state.value.isWaiting)
            assertTrue(press(code))
            assertFalse(player.state.value.canPause)
        }
        play("a")
        assertFalse(press(KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE)) // the rest is for Android, which knows a double tap
        assertTrue(player.state.value.isPlaying)
    }

    @Test
    fun titleAndPictureAreThoseOfTheItem() {
        val cover = Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888)
        val about = Metadata("A song", "A band", "An album", cover)
        stage(catalog = { SimulatedMedia(3.minutes, metadata = about) }) {
            play("a")
            assertEquals("Title of a", metadata.getString(MediaMetadata.METADATA_KEY_TITLE)) // the app says it better
            assertEquals("A band", metadata.getString(MediaMetadata.METADATA_KEY_ARTIST))
            assertEquals("An album", metadata.getString(MediaMetadata.METADATA_KEY_ALBUM))
            assertSame(cover, metadata.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART))
            assertEquals(180_000, metadata.getLong(MediaMetadata.METADATA_KEY_DURATION))
            assertEquals("a", metadata.getString(MediaMetadata.METADATA_KEY_MEDIA_ID))
            assertTrue(checkNotNull(notification).getLargeIcon() != null)
            val sent = seen.metadata.size
            player.pause()
            settle()
            assertEquals(sent, seen.metadata.size)
        }
    }

    @Test
    fun anAddressStaysInTheApp() = stage {
        player.play(listOf(item("a").copy(id = "https://example.com/a.mp3?token=secret"), item("b")))
        pass(1.seconds)
        assertNull(metadata.getString(MediaMetadata.METADATA_KEY_MEDIA_ID))
        assertEquals(listOf(null, "b"), seen.queue?.map { it.description.mediaId })
    }

    @Test
    fun aRadioShowsTheSong() =
        stage(
            catalog = {
                val tags = mapOf("StreamTitle" to "A song")
                SimulatedMedia(duration = null, metadata = Metadata(tags = tags))
            }
        ) {
            play("a")
            assertEquals("A song", metadata.getString(MediaMetadata.METADATA_KEY_TITLE))
            assertEquals("Title of a", metadata.getString(MediaMetadata.METADATA_KEY_ARTIST))
            assertEquals(-1, metadata.getLong(MediaMetadata.METADATA_KEY_DURATION))
            assertEquals(PlaybackState.PLAYBACK_POSITION_UNKNOWN, state.position)
            assertFalse(offers(PlaybackState.ACTION_SEEK_TO))
        }

    @Test
    fun aClipStartsAtZero() = stage {
        player.play(item("a").copy(clip = 60.seconds..90.seconds))
        pass(1.seconds)
        ask { onSeekTo(10_000) }
        pass(1.seconds)
        assertEquals(30_000, metadata.getLong(MediaMetadata.METADATA_KEY_DURATION))
        assertEquals(71, player.position().inWholeSeconds)
        assertEquals(10, state.position / 1000)
    }

    @Test
    fun anAdHasABarOfItsOwn() = stage {
        play("a")
        pass(20.seconds)
        simulation.showAd(Ad("break", duration = 15.seconds))
        settle()
        assertEquals(15_000, metadata.getLong(MediaMetadata.METADATA_KEY_DURATION))
        assertTrue(state.position < 1000, "It is at ${state.position}")
        assertFalse(offers(PlaybackState.ACTION_SEEK_TO))
        assertEquals(emptyList(), state.customActions.map { it.action })
        simulation.showAd(null)
        settle()
        assertTrue(offers(PlaybackState.ACTION_SEEK_TO))
    }

    @Test
    fun othersControlThePlayer() = stage {
        play("a", "b", "c")
        ask { onPause() }
        assertFalse(player.state.value.canPause)
        ask { onPlay() }
        assertTrue(player.state.value.canPause)
        ask { onSkipToNext() }
        assertEquals("b", player.state.value.media?.id)
        ask { onSkipToPrevious() }
        assertEquals("a", player.state.value.media?.id)
        ask { onSkipToQueueItem(2) }
        assertEquals("c", player.state.value.media?.id)
        pass(1.seconds)
        ask { onSeekTo(60_000) }
        assertEquals(60, player.position().inWholeSeconds)
        ask { onFastForward() }
        ask { onRewind() }
        assertEquals(60, player.position().inWholeSeconds)
        ask { onSetPlaybackSpeed(1.5f) }
        ask { onSetPlaybackSpeed(0f) }
        ask { onSetPlaybackSpeed(Float.NaN) }
        assertEquals(1.5f, player.state.value.speed)
        ask { onPlayFromSearch("a song", null) } // there is no library
        assertEquals("c", player.state.value.media?.id)
    }

    @Test
    fun repeatAndShuffleComeInTheWordsOfAndroidX() = stage {
        val name = "android.support.v4.media.session.action"
        fun say(what: String, mode: Int) = ask {
            onCustomAction("$name.SET_${what}_MODE", Bundle().apply { putInt("$name.ARGUMENT_${what}_MODE", mode) })
        }
        play("a", "b")
        val repeats = (0..3).map {
            say("REPEAT", it)
            player.state.value.queue.repeat
        }
        assertEquals(listOf(Repeat.Off, Repeat.One, Repeat.All, Repeat.All), repeats)
        val shuffles = (0..2).map {
            say("SHUFFLE", it)
            player.state.value.queue.isShuffled
        }
        assertEquals(listOf(false, true, true), shuffles)
    }

    @Test
    fun aQueueIsListedAndASingleItemIsNot() = stage {
        play("a")
        assertNull(seen.queue)
        assertFalse(offers(PlaybackState.ACTION_SKIP_TO_PREVIOUS))
        play("a", "b")
        assertEquals(listOf("Title of a", "Title of b"), seen.queue?.map { it.description.title })
        assertTrue(offers(PlaybackState.ACTION_SKIP_TO_NEXT))
        ask { onSkipToNext() }
        assertFalse(offers(PlaybackState.ACTION_SKIP_TO_NEXT))
        assertEquals(1, state.activeQueueItemId)
    }

    @Test
    fun aHiddenPlayerLeavesTheHeadsetToOthers() =
        stage(playsInBackground = false) {
            play("a")
            simulation.interrupt(PauseReason.Background)
            settle()
            assertFalse(seen.isListening)
            simulation.endInterruption()
            settle()
            assertTrue(seen.isListening)
        }

    @Test
    fun oneSessionForOnePlayer() = stage {
        val second = PlaybackSession(app, player)
        settle()
        assertTrue(seen.isReleased)
        session.close() // once more does no harm
        play("a")
        assertTrue(isForeground)
        second.close()
        settle()
        assertFalse(isForeground)
        assertTrue(player.state.value.isPlaying)
    }

    @Test
    fun theEndOfThePlayerIsTheEndOfTheSession() = stage {
        play("a")
        player.close()
        settle()
        assertTrue(seen.isReleased)
        assertFalse(isForeground)
        assertNull(notification)
    }
}
