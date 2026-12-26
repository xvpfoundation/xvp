package com.xvpfoundation.xvp.ui

import android.app.Activity
import android.app.PictureInPictureParams
import android.content.pm.PackageManager
import android.graphics.Rect
import android.os.Looper
import android.util.Rational
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.VideoSize
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.test.SimulatedMedia
import com.xvpfoundation.xvp.ui.Stage.Device
import java.time.Duration
import kotlin.math.abs
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import org.junit.Before
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowActivity

@RunWith(RobolectricTestRunner::class)
@Config(shadows = [PictureInPictureTest.Window::class])
class PictureInPictureTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule
    private lateinit var state: PictureInPictureState

    /** Robolectric forgets what an activity asks for. */
    @Implements(Activity::class)
    class Window : ShadowActivity() {
        var asked: PictureInPictureParams? = null

        @Implementation
        protected fun setPictureInPictureParams(params: PictureInPictureParams) {
            asked = params
        }
    }

    private val asked
        get() = assertNotNull(rule.runOnIdle { Shadow.extract<Window>(rule.activity).asked })

    @Before
    fun aDeviceWithSmallWindows() =
        shadowOf(rule.activity.packageManager).setSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE, true)

    private fun show(
        item: SimulatedMedia = Films.film,
        device: Device = Device.Phone,
        entersOnLeave: Boolean = true,
    ): XvpPlayer {
        val player = stage.simulation { item }.player
        player.open(Films.river)
        stage.show(device) {
            state = rememberPictureInPictureState(player, entersOnLeave)
            VideoPlayer(player, Modifier.padding(top = 100.dp).fillMaxWidth().pictureInPictureSource(state))
        }
        stage.wait(1.seconds)
        return player
    }

    @Test
    fun itOpensByItselfOnlyWhileAFilmPlays() {
        val player = show()
        assertTrue(state.isAvailable)
        assertFalse(asked.isAutoEnterEnabled)
        player.play()
        stage.wait(1.seconds)
        assertTrue(asked.isAutoEnterEnabled)
        assertTrue(asked.isSeamlessResizeEnabled)
        player.pause()
        stage.wait(1.seconds)
        assertFalse(asked.isAutoEnterEnabled)
    }

    /** The state is that of a whole screen, so the screen would be composed again with each change of the player. */
    @Test
    fun theScreenIsNotComposedForThePlayer() {
        val simulation = stage.simulation()
        val player = simulation.player
        player.open(Films.river)
        var count = 0
        stage.show {
            state = rememberPictureInPictureState(player)
            SideEffect { count++ }
            VideoPlayer(player, Modifier.fillMaxWidth().pictureInPictureSource(state))
        }
        stage.wait(1.seconds)
        val before = count
        player.play()
        stage.wait(1.seconds)
        simulation.stall()
        stage.wait(1.seconds)
        simulation.recover()
        player.pause()
        stage.wait(1.seconds)
        assertEquals(before, count)
    }

    @Test
    fun notForSoundAlone() {
        show(SimulatedMedia(videoSize = null)).play()
        stage.wait(1.seconds)
        assertFalse(asked.isAutoEnterEnabled)
    }

    @Test
    fun notIfTheAppDoesNotWantIt() {
        show(entersOnLeave = false).play()
        stage.wait(1.seconds)
        assertFalse(asked.isAutoEnterEnabled)
    }

    @Test
    fun notOnATv() {
        show(device = Device.Tv).play()
        stage.wait(1.seconds)
        assertFalse(asked.isAutoEnterEnabled)
    }

    @Test
    fun itHasTheShapeOfTheFilmAndGrowsOutOfIt() {
        val _ = show(SimulatedMedia(videoSize = VideoSize(640, 480)))
        assertEquals(Rational(4, 3), asked.aspectRatio)
        val density = rule.activity.resources.displayMetrics.density
        // Compose waits until the layout has come to rest, on the clock of the machine and on that of the views. Before
        // the film is open, the player has another shape.
        rule.waitUntil("the window grows out of all of the film", 5_000) {
            rule.runOnUiThread { shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(16)) }
            val place = asked.sourceRectHint ?: Rect()
            abs(place.width() / density - 360) < 2 && abs(place.height() / density - 270) < 2 // as wide as the phone
        }
    }

    @Test
    fun aVeryWideFilmGetsTheWidestWindow() {
        assertEquals(Rational(239, 100), VideoSize(4000, 1000).toRational())
        assertEquals(Rational(100, 239), VideoSize(100, 1000).toRational())
        assertEquals(Rational(16, 9), VideoSize(1920, 1080).toRational())
    }

    @Test
    fun aScreenWithoutAFilmDoesNotOpenIt() {
        val player = stage.simulation().player
        player.play(Films.river)
        var isThere by mutableStateOf(true)
        stage.show {
            if (isThere) {
                val state = rememberPictureInPictureState(player)
                VideoPlayer(player, Modifier.fillMaxSize().pictureInPictureSource(state))
            }
        }
        stage.wait(1.seconds)
        assertTrue(asked.isAutoEnterEnabled)
        isThere = false
        assertFalse(asked.isAutoEnterEnabled)
    }

    @Test
    fun aButtonOfTheAppCanOpenIt() {
        val _ = show()
        rule.runOnIdle { state.enter() }
        assertTrue(rule.runOnIdle { rule.activity.isInPictureInPictureMode })
        rule.runOnUiThread {
            rule.activity.onPictureInPictureModeChanged(true, rule.activity.resources.configuration)
        }
        assertTrue(rule.runOnIdle { state.isActive })
    }
}
