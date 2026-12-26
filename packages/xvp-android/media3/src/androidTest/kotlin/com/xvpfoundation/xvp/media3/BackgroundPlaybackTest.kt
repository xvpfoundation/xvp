package com.xvpfoundation.xvp.media3

import android.accessibilityservice.AccessibilityService
import android.app.Activity
import android.app.Notification
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.media.AudioManager
import android.os.Bundle
import android.os.Process
import android.view.KeyEvent
import androidx.media3.session.MediaButtonReceiver
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.Repeat
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith

/** The example of the documentation, with everything that can command it when nobody sees the app. */
@RunWith(AndroidJUnit4::class)
class BackgroundPlaybackTest {

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context: Context = instrumentation.targetContext
    private val app = context.applicationContext as PodcastApp
    private val player = app.player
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
        val _ = OtherApp.tell(context, "leave")
        player.stop()
        instrumentation.onMain { activity?.finish() }
        awaitHere<Boolean>("the end of the service") {
            val _ = context.stopService(Intent(context, PodcastService::class.java))
            notification() == null
        }
    }

    @Test
    fun anEpisodePlaysOnWithoutTheAppAndItsNotificationHasButtonsThatWork(): Unit = runBlocking {
        openTheApp()
        player.play(listOf("1", "2").map { checkNotNull(app.shows.episode(it)).toMedia() })
        instrumentation.await("playing") { player.state.value.isPlaying }
        leaveTheApp()
        assertGoesOn()

        val notification = instrumentation.await("the notification") { notification() }
        assertEquals("Episode 1", notification.extras.getCharSequence(Notification.EXTRA_TITLE)?.toString())
        assertTrue(notification.extras.containsKey(Notification.EXTRA_MEDIA_SESSION))
        assertTrue(notification.flags and Notification.FLAG_FOREGROUND_SERVICE != 0)

        pressInTheNotification("Pause")
        instrumentation.await("the pause") { player.state.value.status is PlaybackStatus.Paused }
        pressInTheNotification("Play")
        instrumentation.await("playing again") { player.state.value.isPlaying }
        pressInTheNotification("Next")
        instrumentation.await("the next one") { player.state.value.run { media?.id == "2" && isPlaying } }
        instrumentation.await("its title") {
            notification()?.extras?.getCharSequence(Notification.EXTRA_TITLE)?.toString() == "Episode 2"
        }

        // What a headset or a car sends goes to the session that plays, wherever that is.
        press(KeyEvent.KEYCODE_MEDIA_PAUSE)
        instrumentation.await("the second pause") { player.state.value.status is PlaybackStatus.Paused }
        press(KeyEvent.KEYCODE_MEDIA_PLAY)
        instrumentation.await("playing once more") { player.state.value.isPlaying }
        assertGoesOn()
    }

    @Test
    fun whoeverSwipesTheAppAwayEndsOnlyWhatDoesNotPlay(): Unit = runBlocking {
        openTheApp()
        player.play(checkNotNull(app.shows.episode("1")).toMedia())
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
    fun aHeadsetStartsTheLastEpisodeWhenNothingIsOpen(): Unit = runBlocking {
        openTheApp()
        assertEquals(PlaybackStatus.Idle, player.state.value.status)
        val key = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_MEDIA_PLAY)
        val intent = Intent(Intent.ACTION_MEDIA_BUTTON).putExtra(Intent.EXTRA_KEY_EVENT, key)
        context.sendBroadcast(intent.setComponent(ComponentName(context, MediaButtonReceiver::class.java)))
        instrumentation.await("the last episode") { player.state.value.run { media?.id == "1" && isPlaying } }
        leaveTheApp()
        assertGoesOn()
    }

    @Test
    fun anAppInAnotherProcessHasTheWholePlayerInItsHands(): Unit = runBlocking {
        openTheApp()
        val opened = tell("open", "1,2,3")
        assertNotEquals(Process.myPid(), opened.getInt("process"))
        tell("prepare")
        tell("play")
        hear("the first one") { getBoolean("isPlaying") && getLong("position") > 0 }
        assertEquals(listOf("1", "2", "3"), player.state.value.queue.items.map { it.id })
        val seen = tell("look")
        assertEquals("Episode 1", seen.getString("title"))
        assertTrue(seen.getLong("duration") in 3_900..4_100, "${seen.getLong("duration")}")

        tell("add", "4")
        tell("move", 2)
        tell("remove", 1) // This is the one that plays.
        // A controller shows at once what it has asked for, so only the player knows whether that was done.
        awaitHere("the other list") { player.state.value.queue.items.map { it.id } == listOf("3", "2", "4") }
        hear("what came instead") { getString("current") == "2" && getBoolean("isPlaying") }
        tell("next")
        hear("the last one") { getString("current") == "4" && getBoolean("isPlaying") }

        // What the app does itself reaches the other one.
        player.pause()
        hear("the pause") { !getBoolean("isPlaying") }
        tell("stop")
        instrumentation.await("the end") { player.state.value.status == PlaybackStatus.Idle }
        assertEquals("3,2,4", tell("look").getString("ids"))
        tell("clear")
        hear("nothing") { getString("ids") == "" }
    }

    @IgnorableReturnValue
    private fun tell(command: String, argument: Any? = null) = OtherApp.tell(context, command, argument)

    @IgnorableReturnValue
    private suspend fun hear(what: String, isSo: Bundle.() -> Boolean) =
        awaitHere(what) { tell("look").isSo() }

    private suspend fun assertGoesOn() {
        val before = player.position()
        delay(1.seconds)
        assertTrue(player.state.value.isPlaying, "${player.state.value}")
        // Another place is enough: the film has four seconds and begins again.
        assertNotEquals(before, player.position())
    }

    private fun notification(): Notification? =
        context.getSystemService(NotificationManager::class.java).activeNotifications.firstOrNull()?.notification

    private suspend fun pressInTheNotification(name: String) {
        val button =
            instrumentation.await("the button $name") {
                notification()?.actions?.firstOrNull { it.title?.contains(name, ignoreCase = true) == true }
            }
        button.actionIntent.send()
    }

    private fun press(key: Int) {
        val audio = context.getSystemService(AudioManager::class.java)
        audio.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, key))
        audio.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_UP, key))
    }
}
