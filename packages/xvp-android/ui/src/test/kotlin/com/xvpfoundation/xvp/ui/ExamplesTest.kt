package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xvpfoundation.xvp.Marker
import com.xvpfoundation.xvp.MarkerKind
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.test.SimulatedMedia
import com.xvpfoundation.xvp.ui.Stage.Device
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** What the documentation shows. It uses only what apps can use. */
@RunWith(RobolectricTestRunner::class)
class ExamplesTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    @Composable
    private fun TextButton(text: String, modifier: Modifier = Modifier, onClick: () -> Unit) =
        BasicText(text, modifier.clickable(onClick = onClick))

    // The first video

    @Test
    fun aPlayerNeedsOneLine() {
        lateinit var player: XvpPlayer
        stage.show {
            VideoPlayer(retainXvpPlayer(Films.house, playing = true) { stage.simulation().player.also { player = it } })
        }
        stage.wait(1.seconds)
        assertTrue(player.state.value.isPlaying)
        stage.button(R.string.xvp_pause).assertIsDisplayed()
    }

    // Controls of your own

    @Composable
    private fun FilmPlayer(player: XvpPlayer) {
        VideoPlayer(
            player,
            Modifier.fillMaxWidth(),
            controls = { controls ->
                // A tap on the picture brings the bar and sends it away.
                Box(Modifier.matchParentSize().togglesControls(controls)) {
                    if (controls.isVisible) FilmBar(player, controls, Modifier.align(Alignment.BottomCenter))
                }
            },
        )
    }

    @Composable
    private fun FilmBar(player: XvpPlayer, controls: ControlsState, modifier: Modifier = Modifier) {
        val state by player.state.collectAsStateWithLifecycle()
        val timeline = rememberTimelineState(player)
        Row(modifier, verticalAlignment = Alignment.CenterVertically) {
            TextButton(if (state.canPause) "Pause" else "Play", onClick = player::togglePlay)
            TimeText(timeline)
            PlayerTimeline(timeline, Modifier.weight(1f).height(48.dp))
            QualityMenu(state.tracks, controls, player::selectVideo)
        }
    }

    @Composable
    private fun TimeText(timeline: TimelineState) {
        BasicText(timeline.timeText(LocalContext.current))
    }

    @Composable
    private fun QualityMenu(tracks: Tracks, controls: ControlsState, onSelect: (Track.Video?) -> Unit) {
        val context = LocalContext.current
        var isOpen by rememberSaveable { mutableStateOf(false) }
        if (isOpen) LaunchedEffect(controls) { controls.hold() } // the bar stays while the menu is open
        Column {
            TextButton(tracks.currentVideo?.displayName(context) ?: "Auto") { isOpen = true }
            if (!isOpen) return@Column
            tracks.video.forEach { track -> TextButton("to " + track.displayName(context)) { onSelect(track) } }
        }
    }

    @Test
    fun controlsOfTheAppLiveInTheSamePlayer() {
        val player = stage.simulation().player
        player.open(Films.river)
        stage.show(Device.Tablet) { FilmPlayer(player) }
        stage.wait(1.seconds)
        rule.onNodeWithText("Play").performClick()
        stage.wait(2.seconds)
        rule.onNodeWithText("Pause").assertIsDisplayed()
        rule.onNodeWithText("0:02").assertIsDisplayed()
        stage.wait(2.seconds)
        rule.onNodeWithText("Pause").assertDoesNotExist()
        stage.button(R.string.xvp_show_controls).performTouchInput { click(topCenter) }
        rule.onNodeWithText("Pause").performClick()
        rule.onNodeWithText("Play").performClick()
        val current = Films.tracks.video.first()
        rule.onNodeWithText(current.displayName(rule.activity)).performClick()
        stage.wait(10.seconds)
        val other = Films.tracks.video.last()
        rule.onNodeWithText("to " + other.displayName(rule.activity)).performClick()
        stage.wait(1.seconds)
        assertEquals(other, player.state.value.tracks.selectedVideo)
    }

    // The full screen

    @Test
    fun theFullScreenIsTheSamePlayerInAnotherSize() {
        val player = stage.simulation().player
        player.play(Films.river)
        // Without a stage around it, because the button looks whether the player fills the window.
        rule.setContent {
            val pip = rememberPictureInPictureState(player)
            var isFullscreen by rememberSaveable { mutableStateOf(false) }
            Column(Modifier.fillMaxSize()) {
                VideoPlayer(
                    player,
                    Modifier.then(
                            if (isFullscreen || pip.isActive) Modifier.fillMaxSize() else Modifier.fillMaxWidth()
                        )
                        .pictureInPictureSource(pip),
                    controls = { controls ->
                        PlayerControls(player, controls, onFullscreenClick = { isFullscreen = !isFullscreen })
                    },
                )
                if (!isFullscreen && !pip.isActive) BasicText("About this film")
            }
        }
        stage.wait(1.seconds)
        stage.makeSurfaces()
        val surface = rule.runOnIdle { stage.views.last() }
        rule.onNodeWithText("About this film").assertIsDisplayed()
        stage.button(R.string.xvp_enter_fullscreen).performClick()
        stage.wait(1.seconds)
        rule.onNodeWithText("About this film").assertDoesNotExist()
        stage.button(R.string.xvp_exit_fullscreen).assertIsDisplayed()
        assertEquals(surface, rule.runOnIdle { stage.views.last() })
    }

    // A season

    @Test
    fun anAppCanPutMoreOnTopOfTheControls() {
        val episode = Films.house.copy(markers = listOf(Marker(MarkerKind.Credits, 8.minutes)))
        val player = stage.simulation().player
        player.play(listOf(episode, Films.river))
        stage.show {
            val state by player.state.collectAsStateWithLifecycle()
            val timeline = rememberTimelineState(player)
            VideoPlayer(
                player,
                Modifier.fillMaxSize(),
                controls = { controls ->
                    PlayerControls(player, controls)
                    val next = state.queue.next
                    if (timeline.marker?.kind == MarkerKind.Credits && next != null) {
                        TextButton("Next: ${next.title}", Modifier.align(Alignment.CenterEnd), player::next)
                    }
                },
            )
        }
        stage.wait(1.seconds)
        rule.onNodeWithText("Next: River").assertDoesNotExist()
        rule.runOnIdle { player.seekTo(9.minutes) }
        stage.wait(1.seconds)
        rule.onNodeWithText("Next: River").performClick()
        stage.wait(1.seconds)
        assertEquals(Films.river.id, player.state.value.media?.id)
    }

    // Live

    @Test
    fun aWayBackToTheEdgeOfALiveStream() {
        val player = stage.simulation { SimulatedMedia(duration = null) }.player
        player.play(Films.river)
        stage.show {
            val timeline = rememberTimelineState(player)
            Column {
                VideoPlayer(player, Modifier.fillMaxWidth())
                if ((timeline.behindLive ?: Duration.ZERO) > 5.seconds) {
                    TextButton("Back to live", onClick = player::seekToLive)
                }
            }
        }
        stage.wait(1.seconds)
        rule.onNodeWithText("Back to live").assertDoesNotExist()
        rule.runOnIdle { player.seekBy(-(1.minutes)) }
        stage.wait(1.seconds)
        rule.onNodeWithText("Back to live").performClick()
        stage.wait(1.seconds)
        rule.onNodeWithText("Back to live").assertDoesNotExist()
    }

    // A player beside others

    @Test
    fun onePlayerCanBeShownTwice() {
        val player = stage.simulation().player
        player.play(Films.river)
        stage.show {
            Column {
                VideoPlayer(player, Modifier.fillMaxWidth())
                Box { VideoPlayer(player, Modifier.fillMaxWidth(), controls = {}) }
            }
        }
        stage.wait(1.seconds)
        stage.button(R.string.xvp_pause).performClick()
        stage.wait(1.seconds)
        stage.button(R.string.xvp_play).assertIsDisplayed()
    }
}
