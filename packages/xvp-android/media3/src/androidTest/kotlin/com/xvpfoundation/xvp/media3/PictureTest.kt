package com.xvpfoundation.xvp.media3

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.view.SurfaceView
import android.view.TextureView
import android.widget.FrameLayout
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith

/** The pictures of a real film in the views that a player view of Media3 has. */
@RunWith(AndroidJUnit4::class)
class PictureTest {

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context: Context = instrumentation.targetContext
    private val xvp = XvpPlayer(context)
    private lateinit var activity: ScreenActivity
    private lateinit var player: Player
    private var pictures = 0

    @BeforeTest
    fun open() {
        val intent = Intent(context, ScreenActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        activity = instrumentation.startActivitySync(intent) as ScreenActivity
        player = instrumentation.onMain { xvp.asMedia3Player() }
        val listener =
            object : Player.Listener {
                override fun onRenderedFirstFrame() {
                    pictures++
                }
            }
        instrumentation.onMain { player.addListener(listener) }
    }

    @AfterTest
    fun close(): Unit = runBlocking {
        instrumentation.onMain {
            player.release()
            activity.finish()
        }
        xvp.close()
        xvp.awaitClosed()
    }

    private fun play() {
        player.setMediaItem(MediaItem.fromUri("file:///android_asset/Clip.mp4"))
        player.repeatMode = Player.REPEAT_MODE_ALL
        player.prepare()
        player.play()
    }

    @Test
    fun aFilmMovesFromOneViewToAnother(): Unit = runBlocking {
        val texture = instrumentation.onMain { TextureView(activity) }
        instrumentation.onMain {
            val screen = SurfaceView(activity)
            activity.setContentView(FrameLayout(activity).apply { addView(screen) })
            player.setVideoSurfaceView(screen)
            play()
        }
        instrumentation.await("the first picture") { pictures == 1 }
        instrumentation.await("the size") { player.surfaceSize.width > 0 && player.videoSize.width > 0 }

        instrumentation.onMain {
            activity.setContentView(FrameLayout(activity).apply { addView(texture) })
            player.setVideoTextureView(texture)
        }
        instrumentation.await("the first picture in the other view") { pictures == 2 }
        instrumentation.await("something to see") { texture.bitmap?.run { !isBlack() } }
        assertTrue(instrumentation.onMain { player.isPlaying })
        instrumentation.onMain { player.seekTo(2_000) }
        instrumentation.await("the picture of the seek") { pictures == 3 }

        instrumentation.onMain { player.clearVideoTextureView(texture) }
        assertEquals(0, instrumentation.onMain { player.surfaceSize.width })
    }

    private fun Bitmap.isBlack(): Boolean =
        (1..9).all { row -> (1..9).all { Color.luminance(getPixel(width * it / 10, height * row / 10)) < 0.01f } }
}
