package com.xvpfoundation.xvp.session

import android.app.Application
import android.app.Notification
import android.content.ComponentName
import android.content.Intent
import android.media.session.PlaybackState
import com.xvpfoundation.xvp.PauseReason
import com.xvpfoundation.xvp.Repeat
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** When the service and its notification are there, and what is on it. */
@RunWith(RobolectricTestRunner::class)
@Config(shadows = [SeenSession::class])
class ServiceTest {
    @Test
    fun theServiceIsThereAsLongAsItHasAReason() = stage {
        player.open(item("a"))
        pass(1.seconds)
        assertNull(notification) // nobody has played it
        player.setRepeat(Repeat.One)
        player.play()
        settle()
        assertTrue(isForeground)
        pass(30.minutes)
        assertTrue(isForeground)
        player.pause()
        pass(9.minutes)
        assertTrue(isForeground)
        pass(2.minutes)
        assertFalse(isForeground)
        assertNotNull(notification) // from there the viewer can go on
        tap("Play")
        assertTrue(isForeground)
        assertTrue(player.state.value.isPlaying)
        pass(20.minutes)
        assertTrue(isForeground)
        player.stop()
        settle()
        assertFalse(isForeground)
        assertNull(notification)
    }

    @Test
    fun aCallDoesNotEndTheService() = stage {
        play("a")
        simulation.interrupt(PauseReason.OtherApp)
        pass(30.minutes)
        assertTrue(isForeground)
    }

    @Test
    fun whatIsPutAwayStaysAwayUntilItPlays() = stage {
        play("a")
        swipe()
        assertTrue(isForeground) // it plays, so Android wants to see it
        player.pause()
        settle()
        swipe()
        assertFalse(isForeground)
        assertNull(notification)
        player.seekTo(1.minutes)
        settle()
        assertNull(notification)
        player.play()
        settle()
        assertTrue(isForeground)
    }

    @Test
    fun soundGoesOnWhenTheAppIsSwipedAway() = stage {
        play("a")
        removeTask()
        assertTrue(isForeground)
        player.pause()
        settle()
        removeTask()
        assertFalse(isForeground)
        assertNull(notification)
    }

    @Test
    fun stopKeepsTheQueue() = stage {
        play("a", "b")
        ask { onStop() }
        assertFalse(isForeground)
        assertNull(notification)
        assertEquals(PlaybackState.STATE_PAUSED, state.state)
        ask { onPlay() }
        assertTrue(isForeground)
        assertEquals("a", player.state.value.media?.id)
    }

    @Test
    fun theAppDecidesAboutTheBackground() = stage(playsInBackground = false) {
        play("a")
        assertNull(notification)
        assertFalse(isForeground)
        session.playsInBackground = true
        settle()
        assertTrue(isForeground)
        session.playsInBackground = false
        settle()
        assertFalse(isForeground)
        assertNull(notification)
        assertTrue(player.state.value.isPlaying)
    }

    @Test
    @Config(qualifiers = "television")
    fun aFilmOnATvHasNoService() {
        val film = SimulatedMedia(tracks = Tracks(video = listOf(Track.Video("1"))))
        val song = SimulatedMedia(tracks = Tracks(audio = listOf(Track.Audio("1"))))
        stage(catalog = { if (it.id == "film") film else song }) {
            play("film")
            assertNull(notification)
            assertEquals(PlaybackState.STATE_PLAYING, state.state) // voice commands need this
            play("song")
            assertTrue(isForeground)
            play("film")
            assertFalse(isForeground)
        }
    }

    @Test
    @Config(qualifiers = "television")
    fun aSongThatNeverBeginsLeavesATv() {
        val song = SimulatedMedia(tracks = Tracks(audio = listOf(Track.Audio("1"))))
        val away = SimulatedMedia(error = XvpException.Network())
        stage(catalog = { if (it.id == "away") away else song }) {
            play("song")
            assertTrue(isForeground)
            play("away")
            assertFalse(player.state.value.isReady)
            assertTrue(isForeground) // the viewer can try again
            pass(11.minutes)
            assertFalse(isForeground)
        }
    }

    /** An Android that lets an app start a service only as long as somebody sees it, or not even then. */
    class StrictApp : Application() {
        var isHidden = false
        var refuses = false

        override fun startService(service: Intent): ComponentName? {
            check(!isHidden) { "The app is in the background" }
            return super.startService(service)
        }

        override fun startForegroundService(service: Intent): ComponentName? {
            check(!refuses) { "Not now" }
            return super.startForegroundService(service)
        }
    }

    @Test
    @Config(application = StrictApp::class)
    fun aHeadsetStartsTheServiceFromTheBackground() = stage {
        play("a")
        player.pause()
        pass(11.minutes)
        assertFalse(isForeground)
        val android = app as StrictApp
        android.isHidden = true
        ask { onPlay() }
        assertTrue(isForeground)
        assertTrue(player.state.value.isPlaying)

        player.pause()
        pass(11.minutes)
        android.refuses = true
        ask { onPlay() }
        assertFalse(isForeground)
        assertFalse(player.state.value.canPause) // it would play without a sound
        player.play() // by the app itself
        settle()
        assertFalse(player.state.value.canPause)
        android.refuses = false
        ask { onPlay() }
        assertTrue(player.state.value.canPause)
    }

    @Test
    fun aPauseCountsAlsoBeforeTheServiceIsThere() = stage {
        play("a", "b")
        for (pause in listOf<Commands.() -> Unit>({ onPause() }, { player.pause() })) {
            player.pause()
            pass(11.minutes)
            assertFalse(isForeground)
            ask {
                onPlay()
                pause()
            }
            assertFalse(player.state.value.canPause)
        }
        pass(11.minutes)
        ask {
            onPlay()
            onSkipToNext() // takes nothing back
        }
        assertEquals("b", player.state.value.media?.id)
        assertTrue(player.state.value.canPause)
    }

    @Test
    fun aNotificationThatIsOlderThanTheProcessGoesAway() = stage {
        start(Intent(app, PlaybackService::class.java).setAction(SessionNotification.PLAY))
        settle()
        assertFalse(isForeground)
        assertNull(notification)
    }

    @Test
    fun aQueueHasItsButtonsWhereAndroidPutsThem() = stage {
        play("a", "b")
        assertEquals(listOf("Previous", "Pause", "Next"), row)
        tap("Next")
        assertEquals("b", player.state.value.media?.id)
        assertEquals(listOf("Previous", "Pause"), row)
        tap("Previous")
        assertEquals("a", player.state.value.media?.id)
        tap("Pause")
        assertEquals(listOf("Previous", "Play", "Next"), row)
        val compact = checkNotNull(notification).extras.getIntArray(Notification.EXTRA_COMPACT_ACTIONS)
        assertEquals(listOf(0, 1, 2), compact?.toList())
    }

    @Test
    fun aSingleItemGoesTenSecondsBackAndForward() = stage {
        play("a")
        assertEquals(listOf("Back 10 seconds", "Pause", "Forward 10 seconds"), row)
        assertEquals(listOf("Back 10 seconds", "Forward 10 seconds"), state.customActions.map { it.name.toString() })
        val start = player.position()
        tap("Forward 10 seconds")
        tap("Forward 10 seconds")
        ask { onCustomAction(state.customActions.first().action, null) }
        assertEquals(10.seconds, player.position() - start)
    }

    @Test
    fun anAppHasButtonsOfItsOwn() {
        var likes = 0
        val like = SessionButton("like", "Like", R.drawable.xvp_session_repeat) { likes++ }
        stage(listOf(SessionButton.shuffle(), SessionButton.repeat(), like)) {
            play("a", "b")
            assertEquals(listOf("Previous", "Pause", "Next", "Shuffle", "Repeat all", "Like"), row)
            tap("Shuffle")
            tap("Repeat all")
            tap("Like")
            assertTrue(player.state.value.queue.isShuffled)
            assertEquals(Repeat.All, player.state.value.queue.repeat)
            assertEquals(1, likes)
            assertEquals(listOf("Previous", "Pause", "Next", "Play in order", "Repeat this one", "Like"), row)
            session.buttons = listOf(SessionButton("like", "Do not like", R.drawable.xvp_session_repeat_one) { likes-- })
            settle()
            assertEquals(listOf("Previous", "Pause", "Next", "Do not like"), row)
            tap("Do not like")
            assertEquals(0, likes)
        }
    }
}
