package com.xvpfoundation.xvp.ui

import android.os.Looper
import android.view.SurfaceView
import android.view.ViewGroup.LayoutParams
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.FrameLayout
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.performClick
import com.xvpfoundation.xvp.VideoFit
import com.xvpfoundation.xvp.VideoSize
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.test.SimulatedMedia
import java.time.Duration
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

/** The same player in a layout of views. */
@RunWith(RobolectricTestRunner::class)
class XvpPlayerViewTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    private val surfaces
        get() = rule.runOnIdle { stage.views.filterIsInstance<SurfaceView>().toList() }

    private fun film(): XvpPlayer =
        stage.simulation { SimulatedMedia(videoSize = VideoSize(640, 480)) }.player.also { it.open(Films.river) }

    /** A view as the XML of a layout makes it. */
    @Suppress("DEPRECATION") // Robolectric wants a layout file instead, and the tests of a library cannot have one.
    private fun view(fit: String? = null, accent: String? = null): XvpPlayerView =
        rule.runOnUiThread {
            val attributes = Robolectric.buildAttributeSet()
            if (fit != null) attributes.addAttribute(R.attr.xvp_fit, fit)
            if (accent != null) attributes.addAttribute(R.attr.xvp_accent, accent)
            XvpPlayerView(rule.activity, attributes.build())
        }

    /** Shows it 480 pixels wide. */
    private fun show(view: XvpPlayerView, height: Int = WRAP_CONTENT) {
        rule.runOnUiThread {
            val frame = FrameLayout(rule.activity).apply { addView(view, LayoutParams(480, height)) }
            rule.activity.setContentView(frame, LayoutParams(MATCH_PARENT, MATCH_PARENT))
        }
        pass()
    }

    /** Lets a second pass for Compose, and a frame for the views around it. They have a clock of their own. */
    private fun pass() {
        stage.wait(1.seconds)
        rule.runOnUiThread { shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(20)) }
    }

    @Test
    fun itPlaysWithControls() {
        val view = view()
        show(view)
        assertEquals(270, view.height) // as high as most films
        assertTrue(surfaces.isEmpty())
        val player = film()
        rule.runOnUiThread { view.player = player }
        pass()
        assertEquals(360, view.height) // as high as this one
        stage.button(R.string.xvp_play).performClick()
        assertTrue(player.state.value.isPlaying)
        rule.runOnUiThread { view.player = null }
        stage.wait(1.seconds)
        assertTrue(surfaces.isEmpty())
        stage.button(R.string.xvp_pause).assertDoesNotExist()
        assertTrue(player.state.value.canPause) // it is the app that ends it
    }

    @Test
    fun xmlSaysHowTheFilmFits() {
        val names = VideoFit.entries.associateBy { it.name.lowercase() } + (null to VideoFit.Fit)
        for ((name, fit) in names) {
            val view = view(name).apply { player = film() }
            assertEquals(fit, view.fit)
            show(view, height = 240)
            val size = surfaces.single().run { width to height }
            val expected =
                when (fit) {
                    VideoFit.Fit -> 320 to 240
                    VideoFit.Crop -> 480 to 360
                    VideoFit.Stretch -> 480 to 240
                }
            assertEquals(expected, size, name)
        }
    }

    @Test
    fun itHasTheColorOfTheApp() {
        assertEquals(PlayerColors(), view().colors)
        val view = view(accent = "#336699")
        assertEquals(PlayerColors(accent = Color(0xFF336699)), view.colors)
    }

    @Test
    fun itAnswersToKeysAsTheAppWants() {
        val view = view()
        val player = film()
        rule.runOnUiThread {
            view.player = player
            view.input = PlayerInput(seekStep = 30.seconds)
        }
        show(view)
        stage.button(stage.plural(R.plurals.xvp_seek_forward, 30)).performClick()
        assertEquals(30.seconds, stage.position(player))
    }

    @Test
    fun itHasAButtonForTheFullScreenIfTheAppDoesSomethingWithIt() {
        val view = view().apply { player = film() }
        show(view)
        stage.button(R.string.xvp_enter_fullscreen).assertDoesNotExist()
        var clicks = 0
        rule.runOnUiThread { view.onFullscreenClick = { clicks++ } }
        stage.button(R.string.xvp_enter_fullscreen).assertIsDisplayed().performClick()
        assertEquals(1, clicks)
    }

    @Test
    fun itComesBackAfterItWasAway() {
        val player = film()
        val view = view().apply { this.player = player }
        show(view)
        player.play()
        val frame = view.parent as FrameLayout
        rule.runOnUiThread { frame.removeView(view) }
        stage.wait(1.seconds)
        assertFalse(rule.runOnIdle { stage.views.any { it.keepScreenOn } })
        rule.runOnUiThread { frame.addView(view) }
        stage.wait(1.seconds)
        stage.makeSurfaces()
        stage.wait(1.seconds)
        assertEquals(1, surfaces.size)
        assertTrue(player.state.value.isPlaying)
    }
}
