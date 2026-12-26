package com.xvpfoundation.xvp.ui

import android.view.KeyEvent.KEYCODE_DPAD_CENTER
import android.view.SurfaceView
import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.ui.Stage.Device
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Screens as apps have them, in as few lines as they need. */
@RunWith(RobolectricTestRunner::class)
class AppsTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule
    private val clips = List(20) { Media("https://example.com/$it.mp4", title = "Clip $it") }

    /** All players that a screen has made, in their order. */
    private val players = mutableListOf<XvpPlayer>()
    private val open
        get() = players.filter { it.state.value.status != PlaybackStatus.Idle }

    private fun make(): XvpPlayer = stage.simulation().player.also { players += it }

    @Test
    fun aListPlaysWhatIsAtItsTop() {
        stage.show {
            val list = rememberLazyListState()
            val current by remember { derivedStateOf { list.firstVisibleItemIndex } }
            LazyColumn(Modifier.fillMaxSize().testTag("list"), list) {
                itemsIndexed(clips) { index, clip ->
                    Column {
                        val player = retainXvpPlayer(clip, playing = index == current, create = { make() })
                        VideoPlayer(player, Modifier.fillMaxWidth())
                        BasicText(clip.title.orEmpty(), Modifier.height(60.dp))
                    }
                }
            }
        }
        stage.wait(5.seconds)
        assertEquals(listOf("Clip 0"), open.filter { it.state.value.isPlaying }.map { it.state.value.media?.title })
        val first = stage.position(players.first())
        rule.onNode(hasTestTag("list")).performScrollToIndex(10)
        stage.wait(5.seconds)
        assertEquals(listOf("Clip 10"), open.filter { it.state.value.isPlaying }.map { it.state.value.media?.title })
        assertTrue(open.size <= 5, "${open.size}") // those that one sees, and one more
        rule.onNode(hasTestTag("list")).performScrollToIndex(0)
        stage.wait(1.seconds)
        val again = open.single { it.state.value.isPlaying }
        assertEquals("Clip 0", again.state.value.media?.title)
        assertTrue(stage.position(again) >= first, "${stage.position(again)} after $first")
    }

    @Test
    fun twoScreensShareAPlayerAndTheFilmGoesOn() {
        val player = make()
        player.play(clips.first())
        var screen by mutableStateOf("list")
        stage.show {
            AnimatedContent(screen) {
                Box { VideoPlayer(player, if (it == "list") Modifier.height(200.dp) else Modifier.fillMaxSize()) }
            }
        }
        stage.wait(2.seconds)
        for (next in listOf("film", "list", "film")) {
            val before = stage.position(player)
            rule.runOnIdle { screen = next }
            stage.wait(2.seconds)
            assertTrue(player.state.value.isPlaying)
            assertTrue(stage.position(player) - before >= 2.seconds)
            assertEquals(1, rule.runOnIdle { stage.views.filterIsInstance<SurfaceView>().toList().size })
        }
    }

    @Test
    fun aDialogAboveThePlayerTakesTheKeysAndGivesThemBack() {
        val player = make()
        player.play(clips.first())
        var isOpen by mutableStateOf(false)
        stage.show(Device.Tv, isWindow = true) {
            VideoPlayer(player, Modifier.fillMaxSize())
            if (isOpen) Dialog({ isOpen = false }) { BasicText("Still there?") }
        }
        stage.wait(1.seconds)
        rule.runOnIdle { isOpen = true }
        stage.wait(1.seconds)
        assertTrue(player.state.value.isPlaying)
        rule.runOnIdle { isOpen = false }
        stage.wait(5.seconds)
        stage.press(KEYCODE_DPAD_CENTER)
        stage.wait(1.seconds)
        assertFalse(player.state.value.isPlaying)
    }
}
