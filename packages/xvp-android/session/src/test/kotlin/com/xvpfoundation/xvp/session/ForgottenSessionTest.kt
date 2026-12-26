package com.xvpfoundation.xvp.session

import android.app.Application
import android.app.NotificationManager
import android.os.Looper
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.SimulatedEngine
import com.xvpfoundation.xvp.SimulatedItem
import com.xvpfoundation.xvp.XvpPlayer
import java.lang.ref.WeakReference
import java.time.Duration
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadow.api.Shadow

/**
 * An app that forgets to close a player also forgets its session. The garbage collector has a part in these, so they run
 * in real time.
 */
@OptIn(InternalXvpApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(shadows = [SeenSession::class])
class ForgottenSessionTest {
    private val app: Application = RuntimeEnvironment.getApplication()
    private val notifications = shadowOf(app.getSystemService(NotificationManager::class.java))
    private val life = CoroutineScope(Job())
    private lateinit var seen: SeenSession
    private lateinit var forgotten: WeakReference<XvpPlayer>

    @AfterTest fun end() = life.cancel()

    private fun waitUntil(tries: Int = 200, isSo: () -> Boolean): Boolean {
        repeat(tries) {
            shadowOf(Looper.getMainLooper()).idle()
            if (isSo()) return true
            System.gc()
            Thread.sleep(10)
        }
        return false
    }

    /** In functions of their own, so that no register remembers the player. */
    private fun make(act: XvpPlayer.() -> Unit) {
        val engine = SimulatedEngine(life, Dispatchers.Default, TimeSource.Monotonic) { SimulatedItem() }
        val player = XvpPlayer(engine)
        val like = SessionButton("like", "Like", R.drawable.xvp_session_repeat) { player.setSpeed(2f) }
        val session = PlaybackSession(app, player, buttons = listOf(like))
        seen = Shadow.extract(session.platform)
        forgotten = WeakReference(player)
        player.act()
    }

    private fun play() = checkNotNull(forgotten.get()).play()

    private fun pause() = checkNotNull(forgotten.get()).pause()

    private fun close() = checkNotNull(forgotten.get()).close()

    /** The garbage collector is faster than the main thread, which has not heard of the last command yet. */
    private fun collectFirst() =
        repeat(3) {
            System.gc()
            Thread.sleep(10)
        }

    private fun startService(): PlaybackService {
        val service = Robolectric.buildService(PlaybackService::class.java).create().get()
        service.onStartCommand(shadowOf(app).nextStartedService, 0, 1)
        return service
    }

    @Test
    fun aSessionThatNobodyHasClosedKeepsNoPlayer() {
        make { open(item("a")) }
        assertTrue(waitUntil { forgotten.get() == null && seen.isReleased })
    }

    @Test
    fun whatPlaysKeepsItsSessionUntilTheServiceHasGone() {
        make { play(item("a")) }
        assertTrue(waitUntil { shadowOf(app).peekNextStartedService() != null })
        val _ = startService()
        assertFalse(waitUntil(tries = 30) { forgotten.get() == null })
        assertEquals("Title of a", shadowOf(notifications.allNotifications.single()).contentTitle)
        pause()
        assertFalse(waitUntil(tries = 30) { forgotten.get() == null }) // the viewer can go on from the notification
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(11))
        assertTrue(waitUntil { forgotten.get() == null && seen.isReleased })
        assertEquals(emptyList(), notifications.allNotifications)
    }

    @Test
    fun whatPlaysAtOnceIsNotLostBeforeTheMainThreadHasATurn() {
        make { play(item("a")) }
        collectFirst()
        endWhatPlays()
    }

    @Test
    fun whatPlaysLaterIsNotLostBeforeTheMainThreadHasATurn() {
        make { open(item("a")) }
        shadowOf(Looper.getMainLooper()).idle()
        play()
        collectFirst()
        endWhatPlays()
    }

    /** The service has to start. Then all of it ends, because the service of the next test is the same one. */
    private fun endWhatPlays() {
        shadowOf(Looper.getMainLooper()).idle()
        assertNotNull(shadowOf(app).peekNextStartedService())
        val _ = startService()
        assertEquals("Title of a", shadowOf(notifications.allNotifications.single()).contentTitle)
        close()
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(seen.isReleased)
    }
}
