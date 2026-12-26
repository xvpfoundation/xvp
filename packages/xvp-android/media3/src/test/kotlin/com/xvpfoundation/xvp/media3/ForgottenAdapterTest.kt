package com.xvpfoundation.xvp.media3

import android.os.Looper
import android.view.TextureView
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.SimulatedEngine
import com.xvpfoundation.xvp.SimulatedItem
import com.xvpfoundation.xvp.XvpPlayer
import java.lang.ref.WeakReference
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf

/**
 * An app that forgets to close a player can also forget to release what stands in front of it. The garbage collector has
 * a part in these, so they run in real time.
 */
@OptIn(InternalXvpApi::class)
@RunWith(RobolectricTestRunner::class)
class ForgottenAdapterTest {
    private val life = CoroutineScope(Job())
    private val speeds = ArrayList<Float>()

    @AfterTest fun end() = life.cancel()

    private fun newPlayer() =
        XvpPlayer(SimulatedEngine(life, Dispatchers.Default, TimeSource.Monotonic) { SimulatedItem() })

    private fun collect(isDone: () -> Boolean) {
        repeat(100) {
            shadowOf(Looper.getMainLooper()).idle()
            if (isDone()) return
            System.gc()
            Thread.sleep(10)
        }
    }

    @Test
    fun anAdapterThatNobodyHasReleasedKeepsNoPlayer() {
        val (adapter, player) = openAndForget()
        collect { adapter.get() == null && player.get() == null }
        assertNull(adapter.get())
        assertNull(player.get())
    }

    /** In a function of its own, so that no register remembers it. */
    private fun openAndForget(): Pair<WeakReference<Player>, WeakReference<XvpPlayer>> {
        val player = newPlayer()
        val adapter = player.asMedia3Player()
        adapter.setVideoTextureView(TextureView(RuntimeEnvironment.getApplication()))
        player.open(Media("https://example.com/a.mp4", "a"))
        shadowOf(Looper.getMainLooper()).idle()
        return WeakReference(adapter) to WeakReference(player)
    }

    @Test
    fun whoeverOnlyListensHearsAsLongAsThePlayerIsThere() {
        val player = newPlayer()
        listen(player)
        var times = 0
        collect { times++ == 10 }
        player.setSpeed(2f)
        collect { speeds.isNotEmpty() }
        assertEquals(listOf(2f), speeds)
        player.close()
    }

    private fun listen(player: XvpPlayer) {
        val listener =
            object : Player.Listener {
                override fun onPlaybackParametersChanged(playbackParameters: PlaybackParameters) {
                    speeds += playbackParameters.speed
                }
            }
        player.asMedia3Player().addListener(listener)
    }
}
