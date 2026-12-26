package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.ui.Stage.Device
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** What an app puts into the controls. */
@RunWith(RobolectricTestRunner::class)
class PlayerSlotsTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    private val title: SemanticsNodeInteraction
        get() = rule.onNodeWithText("The house at the river")

    private var closed = 0

    @Composable
    private fun Close() = PlayerButton(R.drawable.xvp_back, "Close", { closed++ })

    @IgnorableReturnValue
    private fun show(
        simulation: PlayerSimulation = stage.simulation { Films.film },
        device: Device = Device.Phone,
        language: String = "en",
        controls: @Composable (ControlsState) -> Unit = {
            PlayerControls(simulation.player, it, navigation = { Close() })
        },
    ): PlayerSimulation {
        stage.show(device, language) {
            val size = if (device == Device.Phone) Modifier.fillMaxWidth() else Modifier.fillMaxSize()
            VideoPlayer(simulation.player, size, controls = { controls(it) })
        }
        stage.wait(1.seconds)
        return simulation
    }

    @IgnorableReturnValue
    private fun showFilm(device: Device = Device.Phone, language: String = "en"): PlayerSimulation {
        val simulation = stage.simulation { Films.film }
        simulation.player.open(Films.house)
        return show(simulation, device, language)
    }

    @Test
    fun theWayOutIsInFrontOfTheTitle() {
        showFilm(Device.PhoneOnItsSide)
        val button = stage.button("Close").assertIsDisplayed().getBoundsInRoot()
        val words = title.assertIsDisplayed().getBoundsInRoot()
        val screen = rule.onNodeWithTag(Stage.TAG).getBoundsInRoot()
        assertEquals(12f, (button.left - screen.left).value, absoluteTolerance = 1f) // and its icon 12 dp further
        assertTrue(words.left in button.right..button.right + 1.dp, "$words after $button")
        stage.button("Close").performClick()
        assertEquals(1, closed)
    }

    @Test
    fun inArabicItIsAtTheRight() {
        showFilm(Device.PhoneOnItsSide, "ar")
        val button = stage.button("Close").getBoundsInRoot()
        val screen = rule.onNodeWithTag(Stage.TAG).getBoundsInRoot()
        assertEquals(12f, (screen.right - button.right).value, absoluteTolerance = 1f)
        assertTrue(title.getBoundsInRoot().right <= button.left + 1.dp)
    }

    @Test
    fun itStaysWhenTheTitleMakesRoom() {
        val simulation = showFilm()
        title.assertIsDisplayed()
        simulation.player.selectSubtitles(Films.tracks.subtitles[0])
        stage.wait(1.seconds)
        title.assertDoesNotExist()
        stage.button("Close").assertIsDisplayed()
        simulation.fail(XvpException.Network())
        stage.wait(1.seconds)
        title.assertDoesNotExist()
        stage.button("Close").assertIsDisplayed()
    }

    @Test
    fun itIsAlsoThereWhileThereIsNothingToPlay() {
        show()
        stage.button("Close").assertIsDisplayed()
    }

    @Test
    fun itGoesWithTheControls() {
        val simulation = showFilm()
        simulation.player.play()
        stage.wait(5.seconds)
        stage.button("Close").assertDoesNotExist()
    }

    @Test
    fun anAppCanSayItselfWhatPlays() {
        val simulation = stage.simulation { Films.film }
        simulation.player.open(Films.house)
        show(simulation) { PlayerControls(simulation.player, it, title = { BasicText("Tonight at eight") }) }
        rule.onNodeWithText("Tonight at eight").assertIsDisplayed()
        title.assertDoesNotExist()
    }

    @Test
    fun aButtonOfTheAppWorksLikeTheOthers() {
        val simulation = stage.simulation { Films.film }
        simulation.player.open(Films.house)
        show(simulation, Device.Tablet) {
            PlayerControls(simulation.player, it) {
                PlayerButton(R.drawable.xvp_chapters, "Notes", {}, enabled = false)
                Close()
            }
        }
        stage.button("Notes").assertIsDisplayed().assertIsNotEnabled()
        val button = stage.button("Close").assertIsDisplayed().getBoundsInRoot()
        assertEquals(stage.button(R.string.xvp_settings).getBoundsInRoot().height, button.height)
        stage.button("Close").performClick()
        assertEquals(1, closed)
    }
}
