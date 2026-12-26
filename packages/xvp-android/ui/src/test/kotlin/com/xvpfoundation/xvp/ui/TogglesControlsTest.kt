package com.xvpfoundation.xvp.ui

import android.view.KeyEvent.KEYCODE_DPAD_CENTER
import android.view.KeyEvent.KEYCODE_VOLUME_UP
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.click
import androidx.compose.ui.test.performMouseInput
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Controls that an app makes itself: one button in the middle. */
@RunWith(RobolectricTestRunner::class)
class TogglesControlsTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule
    private lateinit var controls: ControlsState
    private val focus = FocusRequester()

    private fun show(): XvpPlayer {
        val player = stage.simulation().player
        player.play(Films.river)
        stage.show {
            VideoPlayer(
                player,
                Modifier.fillMaxWidth(),
                controls = {
                    controls = it
                    Box(Modifier.matchParentSize().togglesControls(it).focusRequester(focus).focusable()) {
                        val middle = Modifier.align(Alignment.Center)
                        if (it.isVisible) PlayerButton(R.drawable.xvp_play, "Mine", player::togglePlay, middle)
                    }
                },
            )
        }
        stage.wait(1.seconds)
        return player
    }

    private val picture
        get() = stage.button(if (controls.isVisible) R.string.xvp_hide_controls else R.string.xvp_show_controls)

    @Test
    fun aTapShowsAndHidesThem() {
        val _ = show()
        stage.wait(3.seconds)
        assertFalse(controls.isVisible)
        for (isVisible in listOf(true, false, true)) {
            picture.performTouchInput { click(percentOffset(0.2f, 0.2f)) }
            stage.wait(0.5.seconds)
            assertTrue(controls.isVisible == isVisible)
        }
    }

    @Test
    fun aTapOnAButtonIsForTheButtonAndKeepsThem() {
        val player = show()
        repeat(4) {
            stage.wait(2.seconds)
            stage.button("Mine").performTouchInput { click() }
        }
        stage.wait(1.seconds)
        assertTrue(controls.isVisible)
        assertTrue(player.state.value.isPlaying)
        stage.wait(3.seconds)
        assertFalse(controls.isVisible)
    }

    @Test
    fun aMouseKeepsThemWhileItMoves() {
        val _ = show()
        stage.wait(3.seconds)
        picture.performMouseInput {
            moveTo(percentOffset(0.1f, 0.1f))
            moveTo(percentOffset(0.2f, 0.2f))
        }
        stage.wait(1.seconds)
        assertTrue(controls.isVisible)
        picture.performMouseInput { click(percentOffset(0.2f, 0.2f)) }
        stage.wait(1.seconds)
        assertTrue(controls.isVisible)
        picture.performMouseInput { exit() }
        stage.wait(1.seconds)
        assertFalse(controls.isVisible)
    }

    @Test
    fun aKeyBringsThemButNotEachOne() {
        val _ = show()
        rule.runOnIdle { focus.requestFocus() }
        stage.wait(3.seconds)
        stage.press(KEYCODE_VOLUME_UP)
        assertFalse(controls.isVisible)
        stage.press(KEYCODE_DPAD_CENTER)
        assertTrue(controls.isVisible)
    }

    @Test
    fun aScreenReaderFindsThem() {
        val _ = show()
        for (isVisible in listOf(false, true)) {
            picture.performSemanticsAction(SemanticsActions.OnClick)
            stage.wait(1.seconds)
            assertTrue(controls.isVisible == isVisible)
        }
    }
}
