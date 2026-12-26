package com.xvpfoundation.xvp.ui

import android.graphics.Bitmap
import android.view.KeyEvent
import androidx.compose.ui.semantics.SemanticsActions.OnClick
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.percentOffset
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import com.xvpfoundation.xvp.Ad
import com.xvpfoundation.xvp.Cue
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.Metadata
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.test.SimulatedMedia
import com.xvpfoundation.xvp.ui.Stage.Device
import kotlin.test.Test
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.ParameterizedRobolectricTestRunner
import org.robolectric.ParameterizedRobolectricTestRunner.Parameters

/** Every state on every device, for a person who looks at the pictures. The test only sees that nothing fails. */
@RunWith(ParameterizedRobolectricTestRunner::class)
internal class GalleryTest(private val scene: Scene) {

    enum class Scene(val device: Device, val language: String = "en", val fontScale: Float = 1f) {
        Phone(Device.Phone),
        PhoneOnItsSide(Device.PhoneOnItsSide),
        PhoneInArabic(Device.Phone, language = "ar"),
        PhoneInGerman(Device.Phone, language = "de"),
        PhoneWithLargeText(Device.Phone, fontScale = 2f),
        SideWithLargeText(Device.PhoneOnItsSide, language = "ar", fontScale = 2f),
        Tablet(Device.Tablet),
        Tv(Device.Tv),
        Tile(Device.Tile),
    }

    @get:Rule val stage = Stage()
    private val rule = stage.rule

    @IgnorableReturnValue
    private fun play(
        items: List<Media> = listOf(Films.house),
        item: SimulatedMedia = Films.film,
        input: PlayerInput = PlayerInput(),
        hasKeys: Boolean = scene.device == Device.Tv,
    ): PlayerSimulation = stage.play(items, item, scene.device, scene.language, scene.fontScale, hasKeys, input = input)

    private fun save(name: String) = stage.save("$name/${scene.name}")

    private fun showControls() {
        rule.onNode(hasContentDescription(stage.text(R.string.xvp_show_controls))).performSemanticsAction(OnClick)
        stage.wait(300.milliseconds)
    }

    /** On the picture itself. Places are parts of it. */
    private fun touch(gesture: TouchInjectionScope.() -> Unit) {
        stage.button(R.string.xvp_hide_controls).performTouchInput(gesture)
    }

    @Test
    fun playing() {
        val simulation = play()
        simulation.player.selectSubtitles(Films.tracks.subtitles[0])
        simulation.player.seekTo(193.seconds)
        val words = "Do you remember the house at the river?\nI never went back."
        simulation.showCues(listOf(Cue(words, 0.seconds, 1.minutes)))
        stage.wait(1.seconds)
        save("playing")
        stage.wait(4.seconds)
        save("playingAlone")
    }

    @Test
    fun waiting() {
        val simulation = play(item = SimulatedMedia(loadsIn = 1.minutes, tracks = Films.tracks))
        stage.wait(1.seconds)
        save("loading")
        stage.wait(1.minutes)
        simulation.stall()
        stage.wait(12.seconds) // after what is loaded
        save("bufferingAlone")
        showControls()
        save("buffering")
        simulation.disconnect()
        stage.wait(1.seconds)
        save("reconnecting")
        simulation.recover()
        simulation.fail(XvpException.Network())
        stage.wait(1.seconds)
        save("failed")
        simulation.player.play()
        simulation.fail(XvpException.Unsupported())
        stage.wait(1.seconds)
        save("failedForGood")
    }

    @Test
    fun pausedAndEnded() {
        val simulation = play(items = listOf(Films.house, Films.river))
        simulation.player.setMuted(true)
        simulation.player.pause()
        stage.wait(1.seconds)
        save("pausedInQueue")
        simulation.player.skipTo(1)
        simulation.player.seekTo(599.seconds)
        simulation.player.play()
        stage.wait(2.seconds)
        save("ended")
    }

    @Test
    fun ad() {
        val simulation = play()
        simulation.showAd(Ad("ad", index = 0, count = 2, duration = 30.seconds, canSkip = true))
        stage.wait(1.seconds)
        save("ad")
        stage.wait(4.seconds)
        save("adAlone")
    }

    @Test
    fun withoutSound() {
        play(item = SimulatedMedia(tracks = Tracks(video = Films.tracks.video, unsupported = Films.tracks.audio)))
        stage.wait(1.seconds)
        save("mute")
    }

    @Test
    fun live() {
        val simulation = play(listOf(Films.river), SimulatedMedia(duration = null, tracks = Films.tracks))
        stage.wait(1.seconds)
        save("live")
        simulation.player.seekBy((-90).seconds)
        stage.wait(1.seconds)
        save("liveBehind")
    }

    @Test
    fun soundAlone() {
        play(item = SimulatedMedia(videoSize = null))
        stage.wait(5.seconds)
        save("sound")
    }

    @Test
    fun soundWithAPicture() {
        val cover = Bitmap.createBitmap(300, 300, Bitmap.Config.ARGB_8888)
        cover.eraseColor(0xFF802040.toInt())
        play(item = SimulatedMedia(videoSize = null, metadata = Metadata("Moon river", "The band", artwork = cover)))
        stage.wait(1.seconds)
        save("soundWithPicture")
    }

    @Test
    fun twoLanguages() {
        val simulation = play()
        val (first, second) = Films.tracks.subtitles
        simulation.player.selectSubtitles(first)
        simulation.player.selectSecondSubtitles(second)
        val arabic = "\u0647\u0644 \u062A\u0630\u0643\u0631 \u0627\u0644\u0628\u064A\u062A\u061F"
        val words = listOf("Do you remember the house at the river?", arabic)
        simulation.showCues(words.mapIndexed { at, text -> Cue(text, 0.seconds, 1.minutes, isSecond = at == 1) })
        stage.wait(5.seconds)
        save("twoLanguages")
    }

    @Test
    fun keyboard() {
        play(hasKeys = true)
        stage.wait(1.seconds)
        save("keyboard")
        if (scene.device == Device.Tv) return
        stage.press(KeyEvent.KEYCODE_TAB, from = Stage.Keys.Keyboard)
        stage.press(KeyEvent.KEYCODE_TAB, from = Stage.Keys.Keyboard)
        save("keyboardOnButton")
    }

    @Test
    fun levels() {
        play(input = PlayerInput(swipes = true))
        stage.wait(1.seconds)
        for ((x, name) in listOf(0.2f to "brightness", 0.8f to "volume")) {
            touch {
                down(percentOffset(x, 0.35f)) // above the buttons
                repeat(5) { moveBy(percentOffset(0f, -0.06f)) }
            }
            stage.wait(200.milliseconds)
            save(name)
            touch { up() }
            stage.wait(2.seconds)
        }
    }

    @Test
    fun offer() {
        val simulation = play()
        stage.wait(5.seconds)
        simulation.player.seekTo(31.seconds)
        stage.wait(1.seconds)
        save("offerAlone")
    }

    @Test
    fun scrubbing() {
        play()
        stage.button(R.string.xvp_position).performTouchInput {
            down(percentOffset(0.3f, 0.5f))
            moveTo(percentOffset(0.62f, 0.5f))
        }
        stage.wait(500.milliseconds)
        save("scrubbing")
    }

    @Test
    fun gestures() {
        play()
        stage.wait(200.milliseconds)
        if (scene.device == Device.Tv) return
        touch {
            repeat(3) { click(percentOffset(0.85f, 0.55f)); advanceEventTime(100) }
        }
        stage.wait(150.milliseconds)
        save("seeking")
        stage.wait(1.seconds)
        touch { down(percentOffset(0.2f, 0.35f)) }
        stage.wait(700.milliseconds)
        save("fast")
    }

    @Test
    fun menus() {
        if (scene.device == Device.Tile) return
        val simulation = play()
        simulation.player.selectSubtitles(Films.tracks.subtitles[1])
        fun open(page: MenuPage, name: String) {
            stage.button(R.string.xvp_settings).performClick()
            stage.wait(500.milliseconds)
            if (page != MenuPage.All) {
                val line = hasText(stage.text(page.title))
                val _ = rule.onNode(hasScrollToNodeAction()).performScrollToNode(line)
                rule.onNode(line).performClick()
            }
            stage.wait(500.milliseconds)
            save(name)
            rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
            if (page != MenuPage.All) rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
            stage.wait(500.milliseconds)
        }
        open(MenuPage.All, "menu")
        open(MenuPage.Quality, "menuQuality")
        open(MenuPage.Audio, "menuAudio")
        open(MenuPage.Speed, "menuSpeed")
        open(MenuPage.Chapters, "menuChapters")
        stage.button(R.string.xvp_subtitles).performClick()
        stage.wait(500.milliseconds)
        save("menuSubtitles")
    }

    private companion object {
        @JvmStatic @Parameters(name = "{0}") fun scenes(): List<Scene> = Scene.entries
    }
}
