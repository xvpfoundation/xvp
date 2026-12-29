package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.Gravity
import android.widget.FrameLayout
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlin.math.abs
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import org.junit.runner.RunWith

/** Subtitles from a file to the display. */
@RunWith(AndroidJUnit4::class)
class DrawnSubtitlesTest {

    @get:Rule val stage = StageRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()

    @Test
    fun karaokeFollowsASeekOnTheDisplay(): Unit = runBlocking {
        val view = show()
        XvpPlayer(stage.activity).use { player ->
            instrumentation.runOnMainSync { view.player = player }
            player.open(Media("file:///android_asset/karaoke.mkv", start = 0.75.seconds, embeddedFonts = true))
            withTimeout(15.seconds) {
                player.selectSubtitles(player.state.first { it.isReady }.tracks.subtitles.single())
                // In the attached font the two letters are solid blocks. The white part grows over the red.
                player.cues.first { cues -> cues.singleOrNull()?.styles?.any { it.typeface != null } == true }
                val bitmap = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
                val pixels = IntArray(view.width * view.height)
                suspend fun awaitWhite(fraction: Float) {
                    var seen = 0f
                    repeat(20) {
                        bitmap.eraseColor(Color.TRANSPARENT)
                        instrumentation.runOnMainSync { view.draw(Canvas(bitmap)) }
                        bitmap.getPixels(pixels, 0, view.width, 0, 0, view.width, view.height)
                        val white = pixels.count { it == Color.WHITE }
                        val red = pixels.count { it == Color.RED }
                        seen = white.toFloat() / (white + red)
                        if (abs(seen - fraction) < 0.08f) return
                        delay(50.milliseconds)
                    }
                    assertEquals(fraction, seen, absoluteTolerance = 0.08f)
                }
                awaitWhite(0.25f)
                player.seekTo(2.25.seconds)
                awaitWhite(0.75f)
                player.seekTo(1.5.seconds)
                awaitWhite(0.5f)
            }
        }
    }

    @Test
    fun twoPictureTracksAreReadableAtTheSameTime(): Unit = runBlocking {
        val view = show()
        XvpPlayer(stage.activity).use { player ->
            instrumentation.runOnMainSync { view.player = player }
            player.open(Media("file:///android_asset/Signs.mkv", start = 6.seconds))
            withTimeout(20.seconds) {
                val tracks = player.state.first { it.isReady }.tracks.subtitles
                assertEquals(listOf("en", "de", "fr"), tracks.map { it.language })
                for (i in tracks.indices) {
                    player.selectSubtitles(tracks[i])
                    player.selectSecondSubtitles(tracks[(i + 1) % tracks.size])
                    val both = player.cues.first { it.size == 2 }
                    assertEquals(listOf(false, true), both.map { it.isSecond })
                    assertTrue(both.all { it.picture != null })
                    assertTrue(awaitYellow(view, isThere = true).isYellow())
                    assertTrue(awaitYellow(view, isThere = true, above = true).isYellow())
                    player.selectSecondSubtitles(null)
                    player.cues.first { it.size == 1 }
                    assertFalse(awaitYellow(view, isThere = false, above = true).isYellow())
                }
            }
        }
    }

    /** The clip has the same yellow HELLO as a Blu-ray disc, as a DVD and as television have it. */
    @Test
    fun everyKindIsOnTheDisplayAtItsPlaceInItsColor(): Unit = runBlocking {
        val view = show()
        XvpPlayer(stage.activity).use { player ->
            instrumentation.runOnMainSync { view.player = player }
            player.open(Media("file:///android_asset/Signs.mkv", start = 6.seconds))
            withTimeout(20.seconds) { player.state.first { it.isReady } }
            val tracks = player.state.value.tracks.subtitles
            assertEquals(listOf("en", "de", "fr"), tracks.map { it.language })
            for (track in tracks) {
                player.selectSubtitles(track)
                val cue = withTimeout(10.seconds) { player.cues.first { it.isNotEmpty() } }.single()
                assertEquals("", cue.text)
                val picture = assertNotNull(cue.picture).bitmap
                assertTrue(picture.width in 300..320 && picture.height in 70..100, "$cue")
                val seen = awaitYellow(view, isThere = true)
                assertTrue(seen.isYellow(), "${track.language}: ${seen.toHexString()}")
                player.selectSubtitles(null)
                val _ = withTimeout(10.seconds) { player.cues.first { it.isEmpty() } }
                // Otherwise the next one passes because this one is still on the display.
                assertFalse(awaitYellow(view, isThere = false).isYellow(), track.language)
            }
        }
    }

    private fun show(): XvpVideoView {
        lateinit var view: XvpVideoView
        instrumentation.runOnMainSync {
            val activity = stage.activity
            view = XvpVideoView(activity)
            val width = activity.resources.displayMetrics.run { minOf(widthPixels, heightPixels) }
            val place = FrameLayout.LayoutParams(width, width * 9 / 16, Gravity.CENTER)
            activity.setContentView(FrameLayout(activity).apply { addView(view, place) })
        }
        return view
    }

    /** Looks at the left leg of the H until it is there or gone, but not for long. */
    private suspend fun awaitYellow(view: XvpVideoView, isThere: Boolean, above: Boolean = false): Int {
        var seen = 0
        repeat(20) {
            val display = checkNotNull(instrumentation.uiAutomation.takeScreenshot())
            val (left, top) = IntArray(2).also(view::getLocationOnScreen)
            val bitmap = checkNotNull(display.copy(Bitmap.Config.ARGB_8888, false))
            val x = left + 495 * view.width / 1280
            fun dot(y: Int) = bitmap.getPixel(x, top + y * view.height / 720)
            seen = if (above) (515..555).firstOrNull { y -> dot(y).isYellow() }?.let(::dot) ?: 0 else dot(625)
            if (seen.isYellow() == isThere) return seen
            delay(100.milliseconds)
        }
        return seen
    }

    private fun Int.isYellow() = Color.red(this) > 190 && Color.green(this) > 190 && Color.blue(this) < 90
}
