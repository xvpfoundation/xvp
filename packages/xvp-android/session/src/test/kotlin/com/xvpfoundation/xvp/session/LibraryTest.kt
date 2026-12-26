package com.xvpfoundation.xvp.session

import android.app.Application
import android.content.ComponentName
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.res.Resources
import android.media.session.MediaSessionManager.RemoteUserInfo
import android.media.session.PlaybackState
import android.os.Bundle
import android.os.Process
import android.service.media.MediaBrowserService
import android.service.media.MediaBrowserService.BrowserRoot
import android.view.KeyEvent
import com.xvpfoundation.xvp.PlaybackQueue
import com.xvpfoundation.xvp.Repeat
import java.io.IOException
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.awaitCancellation
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowService

/** What cars and Android itself can choose from while the app has no screen. */
@RunWith(RobolectricTestRunner::class)
@Config(shadows = [SeenSession::class, SeenSession.Keys::class], application = LibraryTest.App::class)
class LibraryTest {
    /** Has the value of `res/values` that an app with a library has. */
    class App : Application(), PlaybackLibraryHost {
        override lateinit var library: PlaybackLibrary

        override fun attachBaseContext(base: Context) {
            val own = base.resources
            @Suppress("DEPRECATION")
            val resources =
                object : Resources(own.assets, own.displayMetrics, own.configuration) {
                    override fun getBoolean(id: Int) = id == R.bool.xvp_library || super.getBoolean(id)
                }
            super.attachBaseContext(object : ContextWrapper(base) { override fun getResources(): Resources = resources })
        }
    }

    private class Songs(override val session: PlaybackSession) : PlaybackLibrary {
        val answer = CompletableDeferred<Unit>()
        var last: PlaybackQueue? = PlaybackQueue(listOf(item("a"), item("b")), index = 1, repeat = Repeat.All)

        override suspend fun children(parentId: String?): List<LibraryItem> =
            when (parentId) {
                null -> listOf(LibraryItem("album", "An album", isFolder = true))
                "album" -> listOf(LibraryItem("a", "A song", "A band", "content://app/a"))
                else -> throw IOException("The server is away")
            }

        override suspend fun queue(itemId: String): PlaybackQueue? =
            when (itemId) {
                "slow" -> awaitCancellation()
                "late" -> {
                    answer.await()
                    PlaybackQueue(listOf(item("late")))
                }
                "gone" -> null
                "broken" -> throw IOException("The server is away")
                else -> PlaybackQueue(listOf(item(itemId), item("b")))
            }

        override suspend fun lastPlayed(): PlaybackQueue? = last

        override suspend fun search(query: String): List<LibraryItem> =
            listOf(LibraryItem("album", "An album", isFolder = true), LibraryItem("found", query))

        override fun allows(packageName: String, uid: Int): Boolean = packageName == "a.friend"
    }

    private fun library(test: Stage.(Songs) -> Unit) = stage {
        val songs = Songs(session)
        (app as App).library = songs
        test(songs)
    }

    @Test
    fun playGoesOnWithWhatPlayedLast() = library {
        assertTrue(offers(PlaybackState.ACTION_PLAY))
        ask { onPlay() }
        pass(1.seconds)
        assertEquals("b", player.state.value.media?.id)
        assertEquals(Repeat.All, player.state.value.queue.repeat)
        assertTrue(player.state.value.isPlaying)
        assertTrue(isForeground)
    }

    @Test
    fun whereNothingPlayedNothingStarts() = library { songs ->
        songs.last = null
        ask { onPlay() }
        assertFalse(isForeground)
        assertNull(notification)
    }

    @Test
    fun aCarChoosesASong() = library {
        ask { onPlayFromMediaId("a", null) }
        assertEquals(listOf("a", "b"), player.state.value.queue.items.map { it.id })
        assertTrue(player.state.value.canPause)
        ask { onPlayFromMediaId("gone", null) }
        ask { onPlayFromMediaId("broken", null) }
        assertEquals("a", player.state.value.media?.id)
        ask { onPlayFromMediaId(LibraryService.RECENT, null) }
        assertEquals("b", player.state.value.media?.id)
    }

    @Test
    fun wordsFindTheFirstThatIsNoFolder() = library {
        ask { onPlayFromSearch("a song", null) }
        assertEquals("found", player.state.value.media?.id)
        ask { onPlayFromSearch("", null) }
        assertEquals("b", player.state.value.media?.id)
    }

    @Test
    fun aLateAnswerDoesNotReplaceWhatTheViewerHasChosenSince() {
        val choices =
            listOf<Stage.() -> Unit>(
                { player.play(item("b")) },
                { player.open(item("b")) },
                { player.skipTo(1) },
                { ask { onSkipToQueueItem(1) } },
            )
        for (choose in choices) library { songs ->
            play("a", "b")
            ask { onPlayFromMediaId("late", null) }
            choose()
            pass(3.seconds)
            songs.answer.complete(Unit)
            pass(1.seconds)
            assertEquals("b", player.state.value.media?.id)
        }
    }

    @Test
    fun aLateAnswerCountsIfOnlyTheNextSongHasBegun() = library { songs ->
        play("a", "b")
        player.seekTo(Duration.INFINITE)
        ask { onPlayFromMediaId("late", null) }
        pass(1.seconds)
        assertEquals("b", player.state.value.media?.id)
        songs.answer.complete(Unit)
        settle()
        pass(1.seconds)
        assertEquals("late", player.state.value.media?.id)
        assertTrue(player.state.value.isPlaying)
    }

    /** Android starts the app for the receiver, and that is how the library and its session come to be. */
    @Test
    @Config(sdk = [26, 37])
    fun aHeadsetStartsAnAppThatIsNotRunning() = library {
        assertEquals(ComponentName(app, MediaButtonReceiver::class.java), seen.receiver)
        fun press(action: String) {
            val key = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_MEDIA_PLAY)
            MediaButtonReceiver().onReceive(app, Intent(action).putExtra(Intent.EXTRA_KEY_EVENT, key))
            settle()
            pass(1.seconds)
        }
        press("something else")
        assertFalse(isForeground)
        press(Intent.ACTION_MEDIA_BUTTON)
        assertEquals("b", player.state.value.media?.id)
        assertTrue(player.state.value.isPlaying)
        assertTrue(isForeground)
    }

    /** Android permits the service only shortly after the button, and a server can take longer than that. */
    @Test
    fun theServiceIsThereBeforeTheAnswer() = library {
        ask { onPlayFromMediaId("slow", null) }
        assertTrue(isForeground)
        pass(30.seconds)
        assertTrue(isForeground)
        ask { onPause() }
        assertFalse(isForeground)
        ask { onPlayFromMediaId("slow", null) }
        pass(11.minutes)
        assertFalse(isForeground) // but nobody waits for ever
        ask { onPlayFromMediaId("a", null) } // the last one counts
        assertEquals("a", player.state.value.media?.id)
    }

    /** Robolectric calls the service without the message that says who asks. */
    @Implements(MediaBrowserService::class)
    class Asked : ShadowService() {
        @Implementation fun getCurrentBrowserInfo() = RemoteUserInfo("a.stranger", 1, 1)
    }

    @Test
    @Config(shadows = [SeenSession::class, SeenSession.Keys::class, Asked::class])
    fun theLibraryIsOpenToThoseThatMay() = library {
        val service = Robolectric.buildService(LibraryService::class.java).create().get()
        assertNotNull(service.sessionToken)
        val stranger = Process.myUid() + 1
        assertNull(service.onGetRoot("a.stranger", stranger, null))
        assertEquals(LibraryService.ROOT, service.onGetRoot("a.friend", stranger, null)?.rootId)
        assertEquals(LibraryService.ROOT, service.onGetRoot("android", Process.SYSTEM_UID, null)?.rootId)
        val recent = Bundle().apply { putBoolean(BrowserRoot.EXTRA_RECENT, true) }
        val root = assertNotNull(service.onGetRoot(app.packageName, Process.myUid(), recent))
        assertEquals(LibraryService.RECENT, root.rootId)
        assertTrue(root.extras.getBoolean(BrowserRoot.EXTRA_RECENT))
    }

    @Test
    @Config(application = Application::class)
    fun withoutALibraryNobodySeesOne() = stage {
        assertFalse(offers(PlaybackState.ACTION_PLAY))
        assertNull(seen.receiver)
        val service = Robolectric.buildService(LibraryService::class.java).create().get()
        assertNull(service.onGetRoot(app.packageName, Process.myUid(), null))
    }
}
