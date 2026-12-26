package com.xvpfoundation.xvp.ui

import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.FrameLayout
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.DpRect
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The controls and the bars of the system. A pixel is a dp here. */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w360dp-h640dp-mdpi")
class MarginsTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    /** Those of a phone with a clock at the top, a camera at the left and three buttons at the bottom. */
    private val bars = WindowInsets(left = 20, top = 40, right = 0, bottom = 48)

    private val player: XvpPlayer by lazy {
        stage.simulation { Films.film }.player.also { it.open(Films.house) }
    }

    @Composable
    private fun Player(modifier: Modifier) =
        VideoPlayer(player, modifier.testTag("player"), controls = { PlayerControls(player, it, windowInsets = bars) })

    private fun show(content: @Composable () -> Unit) {
        rule.setContent(content)
        stage.wait(1.seconds)
    }

    private fun SemanticsNodeInteraction.bounds(): DpRect =
        fetchSemanticsNode().boundsInWindow.run { DpRect(left.dp, top.dp, right.dp, bottom.dp) }

    private val picture
        get() = rule.onNodeWithTag("player").bounds()

    private val title
        get() = rule.onNodeWithText("The house at the river").bounds()

    private val line
        get() = stage.button(R.string.xvp_position).bounds()

    private val play
        get() = stage.button(R.string.xvp_play).bounds()

    /** How far the parts are away from the sides of the player, beyond what they always are. */
    private fun assertMargins(left: Int = 0, top: Int = 0, bottom: Int = 0) {
        assertEquals(16f + top, (title.top - picture.top).value, "title $title in $picture")
        assertEquals(16f + left, (title.left - picture.left).value, "title $title in $picture")
        assertEquals(7f + left, (line.left - picture.left).value, "line $line in $picture")
        assertEquals(0f + bottom, (picture.bottom - line.bottom).value, "line $line in $picture")
        // What is in the middle of the picture stays there.
        assertEquals((picture.left + picture.right).value / 2, (play.left + play.right).value / 2, 1f)
        assertEquals((picture.top + picture.bottom).value / 2, (play.top + play.bottom).value / 2, 1f)
    }

    @Test
    fun aPlayerThatFillsTheWindowStaysAwayFromAllOfThem() {
        show { Player(Modifier.fillMaxSize()) }
        assertMargins(left = 20, top = 40, bottom = 48)
    }

    @Test
    fun aPlayerAtTheTopOfAPageHasNothingToDoWithTheBottom() {
        show { Player(Modifier.fillMaxWidth()) }
        assertMargins(left = 20, top = 40)
    }

    @Test
    fun aPlayerInTheMiddleHasNoMarginForWhatIsFarAway() {
        show {
            Column(Modifier.padding(start = 30.dp)) {
                Spacer(Modifier.height(100.dp))
                Player(Modifier.fillMaxWidth())
            }
        }
        assertMargins()
    }

    @Test
    fun aBarThatIsOnlyPartlyOverItCountsPartly() {
        show {
            Column {
                Spacer(Modifier.height(10.dp))
                Player(Modifier.fillMaxWidth())
            }
        }
        assertMargins(left = 20, top = 30)
    }

    @Test
    fun whatAParentHasTakenCareOfDoesNotCount() {
        show { Player(Modifier.consumeWindowInsets(WindowInsets(left = 20, top = 25)).fillMaxSize()) }
        assertMargins(top = 15, bottom = 48)
    }

    /** Shows a view as in an app without Compose, with bars as Android tells them. */
    private fun showView(top: Int, height: Int = WRAP_CONTENT) {
        lateinit var view: View
        rule.runOnUiThread {
            view = XvpPlayerView(rule.activity).also { it.player = player }
            val frame = FrameLayout(rule.activity)
            frame.addView(view, FrameLayout.LayoutParams(MATCH_PARENT, height).apply { topMargin = top })
            rule.activity.setContentView(frame)
        }
        stage.wait(1.seconds)
        rule.runOnUiThread {
            val bars = Insets.of(20, 40, 0, 48)
            val insets = WindowInsetsCompat.Builder().setInsets(WindowInsetsCompat.Type.systemBars(), bars).build()
            val _ = ViewCompat.dispatchApplyWindowInsets(view, insets)
        }
        stage.wait(1.seconds)
    }

    @Test
    fun aViewAtTheTopOfThePageStaysAwayFromTheClock() {
        showView(top = 0)
        assertEquals(56f, title.top.value)
        assertEquals(36f, title.left.value)
    }

    @Test
    fun aViewInTheMiddleOfAPageDoesNot() {
        showView(top = 100)
        assertEquals(116f, title.top.value)
        assertEquals(36f, title.left.value)
    }
}
