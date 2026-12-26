package com.xvpfoundation.xvp.session

import android.accessibilityservice.AccessibilityService
import android.app.Activity
import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.media.session.PlaybackState
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.os.Process
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.Repeat
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith

/** The example of the README, with everything that can command it when nobody sees the app. */
@RunWith(AndroidJUnit4::class)
class BackgroundTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context: Context = instrumentation.targetContext
    private val app = context.applicationContext as PodcastApp
    private val player = app.podcasts.player
    private var activity: Activity? = null

    @BeforeTest
    fun goRound() = player.setRepeat(Repeat.One)

    private fun openTheApp() {
        val intent = Intent(context, PodcastActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        activity = instrumentation.startActivitySync(intent)
    }

    private suspend fun leaveTheApp() {
        assertTrue(instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME))
        instrumentation.await("the activity is gone") { activity?.hasWindowFocus() == false }
        delay(2.seconds) // XVP would pause within this time if nothing kept it.
    }

    @AfterTest
    fun leave(): Unit = runBlocking {
        tell("leave")
        player.stop()
        instrumentation.onMain { activity?.finish() }
        awaitHere<Boolean>("the end of the service") { notification() == null }
    }

    @Test
    fun anEpisodePlaysOnWithoutTheAppAndItsNotificationHasButtonsThatWork(): Unit = runBlocking {
        openTheApp()
        player.play(Shows().episodes("show"))
        instrumentation.await("playing") { player.state.value.isPlaying }
        leaveTheApp()
        assertGoesOn()
        val notification = awaitHere("the notification") { notification() }
        assertEquals("Episode 1", notification.extras.getCharSequence(Notification.EXTRA_TITLE)?.toString())
        assertTrue(notification.extras.containsKey(Notification.EXTRA_MEDIA_SESSION))
        assertTrue(notification.flags and Notification.FLAG_FOREGROUND_SERVICE != 0)

        pressInTheNotification("Pause")
        instrumentation.await("the pause") { player.state.value.status is PlaybackStatus.Paused }
        pressInTheNotification("Play")
        instrumentation.await("playing again") { player.state.value.isPlaying }
        pressInTheNotification("Next")
        instrumentation.await("the next one") { player.state.value.run { media?.id == "2" && isPlaying } }
        awaitHere<Boolean>("its title") {
            notification()?.extras?.getCharSequence(Notification.EXTRA_TITLE)?.toString() == "Episode 2"
        }

        // What a headset or a car sends goes to the session that plays, wherever that is.
        press("PAUSE")
        instrumentation.await("the second pause") { player.state.value.status is PlaybackStatus.Paused }
        press("PLAY")
        instrumentation.await("playing once more") { player.state.value.isPlaying }
        assertGoesOn()
    }

    @Test
    fun whoeverSwipesTheAppAwayEndsOnlyWhatDoesNotPlay(): Unit = runBlocking {
        openTheApp()
        player.play(Shows().episodes("show"))
        awaitHere("the notification") { notification() }
        instrumentation.onMain { activity?.finishAndRemoveTask() }
        delay(2.seconds)
        assertGoesOn()

        openTheApp()
        player.pause()
        delay(1.seconds)
        instrumentation.onMain { activity?.finishAndRemoveTask() }
        awaitHere<Boolean>("the end of the service") { notification() == null }
    }

    @Test
    fun aHeadsetStartsTheLastEpisodeWhenNobodySeesTheApp(): Unit = runBlocking {
        openTheApp()
        player.play(Shows().episodes("show"))
        instrumentation.await("playing") { player.state.value.isPlaying }
        assertGoesOn() // Android sends the button to the app that was heard last
        player.stop()
        awaitHere<Boolean>("the end of the service") { notification() == null }
        leaveTheApp()
        press("PLAY")
        instrumentation.await("the last episode") { player.state.value.run { media?.id == "2" && isPlaying } }
        assertGoesOn()
        val flags = awaitHere("the notification") { notification() }.flags
        assertTrue(flags and Notification.FLAG_FOREGROUND_SERVICE != 0)
    }

    @Test
    fun aCarFindsAnEpisodeAndPlaysIt(): Unit = runBlocking {
        openTheApp()
        leaveTheApp()
        val connected = tell("connect")
        assertNotEquals(Process.myPid(), connected.getInt("process"))
        val root = checkNotNull(connected.getString("root"))
        assertEquals(listOf("show A show false"), tell("list", root).texts("items"))
        assertEquals(
            listOf("1 Episode 1 true", "2 Episode 2 true", "3 Episode 3 true"),
            tell("list", "show").texts("items"),
        )
        tell("choose", "3")
        hear("the episode") { getString("title") == "Episode 3" && getInt("state") == PlaybackState.STATE_PLAYING }
        assertGoesOn()
        val seen = tell("look")
        assertEquals(3, seen.getInt("queue"))
        assertTrue(seen.getLong("duration") in 3_900..4_100, "${seen.getLong("duration")}")
        assertEquals(listOf("Back 10 seconds", "Forward 30 seconds"), seen.texts("buttons"))
        tell("pause")
        hear("the pause") { getInt("state") == PlaybackState.STATE_PAUSED }
        tell("seek", 2_000)
        hear("the other place") { getLong("position") == 2_000L }
        tell("press", "${PREFIX}SEEK_BACK")
        hear("the start") { getLong("position") == 0L }
        tell("play")
        hear("playing again") { getInt("state") == PlaybackState.STATE_PLAYING }
        tell("stop")
        awaitHere<Boolean>("the end of the service") { notification() == null }
        assertEquals("3", player.state.value.media?.id)
    }

    /** What the media controls do after a restart of the device. */
    @Test
    fun androidGoesOnWithTheLastEpisode(): Unit = runBlocking {
        openTheApp()
        leaveTheApp()
        val root = checkNotNull(tell("connect", "recent").getString("root"))
        assertEquals(listOf("$root Episode 2 true"), tell("list", root).texts("items"))
        tell("play")
        hear("the last one") { getString("title") == "Episode 2" && getInt("state") == PlaybackState.STATE_PLAYING }
        assertGoesOn()
    }

    @Test
    fun theLockScreenGoesRoundWithAPartThatRepeats(): Unit = runBlocking {
        openTheApp()
        tell("connect")
        player.play(Shows().episodes("show"))
        instrumentation.await("playing") { player.state.value.run { isPlaying && isReady } }
        player.setRepeatedRange(1.seconds..2.seconds)
        player.seekTo(1.seconds)
        hear("the part") { getLong("position") in 900..1_500 }
        repeat(20) {
            delay(200.milliseconds)
            val place = tell("look").getLong("position")
            assertTrue(place in 900..2_700, "The bar is at $place, the player at ${player.position()}")
        }
    }

    /** Android shows a player for each session, so nobody may leave one behind. */
    @Test
    fun aPlayerHasOneSessionAndTakesItAlong(): Unit = runBlocking {
        val before = countSessions()
        val own = XvpPlayer(context)
        val first = PlaybackSession(context, own)
        val second = PlaybackSession(context, own)
        awaitHere<Boolean>("one session") { countSessions() == before + 1 }
        first.close()
        own.close()
        awaitHere<Boolean>("the end of $second") { countSessions() == before }
    }

    private fun countSessions(): Int =
        shell("dumpsys media_session").lines().count { it.trim() == "package=${context.packageName}" }

    private fun Bundle.texts(name: String): List<String> = getStringArrayList(name).orEmpty()

    @IgnorableReturnValue
    private fun tell(command: String, argument: Any? = null): Bundle = Car.tell(context, command, argument)

    @IgnorableReturnValue
    private suspend fun hear(what: String, isSo: Bundle.() -> Boolean) = awaitHere(what) { tell("look").isSo() }

    private suspend fun assertGoesOn() {
        delay(1.seconds)
        val before = player.position()
        // Another place is enough: the episode has four seconds and begins again.
        instrumentation.await("another place than $before") { player.position() != before }
        assertTrue(player.state.value.isPlaying, "${player.state.value}")
    }

    private fun notification(): Notification? =
        context.getSystemService(NotificationManager::class.java).activeNotifications.firstOrNull()?.notification

    private suspend fun pressInTheNotification(name: String) {
        val button =
            awaitHere("the button $name") { notification()?.actions?.firstOrNull { it.title?.toString() == name } }
        button.actionIntent.send()
    }

    /** A key as the system gets it from a headset, not from this app. */
    @IgnorableReturnValue
    private fun press(key: String): String = shell("input keyevent KEYCODE_MEDIA_$key")

    private fun shell(command: String): String =
        ParcelFileDescriptor.AutoCloseInputStream(instrumentation.uiAutomation.executeShellCommand(command))
            .bufferedReader()
            .use { it.readText() }
}
