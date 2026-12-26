package com.xvpfoundation.xvp.ui

import android.view.SurfaceView
import android.view.TextureView
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalInspectionMode
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.Cue
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.Metadata
import com.xvpfoundation.xvp.PlaybackQueue
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.Progress
import com.xvpfoundation.xvp.XvpException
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

/**
 * What Android Studio shows. There all of it runs without an activity, a decoder and a system service. The functions
 * with `@Preview` are missing, because their library is no dependency of ours.
 */
@RunWith(RobolectricTestRunner::class)
class PreviewTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    private fun preview(device: Device = Device.Phone, content: @Composable () -> Unit) {
        stage.show(device) { CompositionLocalProvider(LocalInspectionMode provides true, content) }
        stage.wait(1.seconds)
        val views = rule.runOnIdle { stage.views.filter { it is SurfaceView || it is TextureView }.toList() }
        assertTrue(views.isEmpty(), "$views")
    }

    @Test
    fun aPlayer() {
        preview { VideoPlayer(PreviewXvpPlayer(), Modifier.fillMaxWidth()) }
        stage.button(R.string.xvp_play).assertIsDisplayed()
        rule.onNodeWithText("3:00").assertIsDisplayed()
        stage.save("preview/player")
    }

    @Test
    fun aPlayerWithEverything() {
        val media = Media("film", title = "The house at the river", artist = "Season 1, episode 3")
        val cues = listOf(Cue("Do you remember the house at the river?", Duration.ZERO, 10.minutes))
        val state =
            PlayerState(
                status = PlaybackStatus.Playing,
                queue = PlaybackQueue(listOf(media, Films.river)),
                metadata = Metadata(title = media.title, artist = media.artist),
                duration = 10.minutes,
                isReady = true,
                tracks = Films.tracks,
                chapters = Films.chapters,
            )
        val progress = Progress(media, 4.minutes, Duration.ZERO..10.minutes, listOf(3.minutes..7.minutes))
        preview(Device.Tablet) { VideoPlayer(PreviewXvpPlayer(state, progress, cues)) }
        stage.button(R.string.xvp_pause).assertIsDisplayed()
        rule.onNodeWithText("The house at the river").assertIsDisplayed()
        rule.onNodeWithText("Do you remember the house at the river?").assertIsDisplayed()
        stage.save("preview/everything")
    }

    @Test
    fun aFailure() {
        val state = PlayerState(PlaybackStatus.Failed(XvpException.Network()))
        preview { VideoPlayer(PreviewXvpPlayer(state)) }
        stage.words(R.string.xvp_try_again).assertIsDisplayed()
    }

    @Test
    fun aPoster() {
        val player = PreviewXvpPlayer(PlayerState(PlaybackStatus.Loading))
        preview { VideoPoster(player, Modifier.size(320.dp, 180.dp)) }
    }

    @Test
    fun subtitlesAlone() {
        val player = PreviewXvpPlayer(cues = listOf(Cue("Hello", Duration.ZERO, 10.minutes)))
        preview { VideoSubtitles(player, Modifier.size(320.dp, 180.dp)) }
        rule.onNodeWithText("Hello").assertIsDisplayed()
    }

    @Test
    fun aTimelineAlone() {
        preview { PlayerTimeline(rememberTimelineState(PreviewXvpPlayer()), Modifier.fillMaxWidth().height(48.dp)) }
        stage.button(R.string.xvp_position).assertIsDisplayed()
    }

    @Test
    fun controlsAlone() {
        val player = PreviewXvpPlayer()
        preview { PlayerControls(player, rememberControlsState(player), Modifier.size(320.dp, 180.dp)) }
        stage.button(R.string.xvp_play).assertIsDisplayed()
    }

    @Test
    fun aTitleAndAButtonAlone() {
        val player = PreviewXvpPlayer(PlayerState(metadata = Metadata(title = "River", artist = "Season 1")))
        preview {
            Row(Modifier.fillMaxWidth()) {
                PlayerButton(R.drawable.xvp_back, "Leave", {})
                PlayerTitle(player)
            }
        }
        rule.onNodeWithText("River").assertIsDisplayed()
        rule.onNodeWithText("Season 1").assertIsDisplayed()
        rule.onNodeWithContentDescription("Leave").assertIsDisplayed()
    }

    @Test
    fun aPlaceForPictures() {
        val player = PreviewXvpPlayer()
        preview { VideoSurface(player, Modifier.size(320.dp, 180.dp)) }
    }

    @Test
    fun aPlaceForPicturesWithEffects() {
        val player = PreviewXvpPlayer()
        preview { VideoTexture(player, Modifier.size(320.dp, 180.dp)) }
    }

    @Test
    fun theSmallWindow() {
        val player = PreviewXvpPlayer()
        var isAvailable: Boolean? = null
        preview {
            val state = rememberPictureInPictureState(player)
            isAvailable = state.isAvailable
            VideoPlayer(player, Modifier.pictureInPictureSource(state))
        }
        assertEquals(false, isAvailable)
    }

    /** Snow is as bright as a film can be, and white words have to be there, too. */
    private fun checkTitleOnWhite(device: Device) {
        val state =
            PlayerState(
                status = PlaybackStatus.Paused(),
                queue = PlaybackQueue(listOf(Films.river)),
                metadata = Metadata(title = "River", artist = "Season 1"),
                duration = 10.minutes,
                isReady = true,
            )
        val player = PreviewXvpPlayer(state)
        stage.show(device, isWindow = true) {
            Box(Modifier.fillMaxSize().background(Color.White)) {
                PlayerControls(player, rememberControlsState(player), Modifier.fillMaxSize())
            }
        }
        stage.wait(1.seconds)
        val picture = stage.picture()
        for (words in listOf("River", "Season 1")) {
            val place = rule.onNodeWithText(words).fetchSemanticsNode().boundsInRoot
            val behind = Color(picture.getPixel(place.left.toInt() - 4, place.center.y.toInt()))
            val contrast = 1.05f / (behind.luminance() + 0.05f)
            assertTrue(contrast >= 3.5f, "$words: $contrast")
        }
    }

    @Test
    fun oneCanReadTheTitleOnAWhitePictureOnATv() = checkTitleOnWhite(Device.Tv)

    @Test
    fun oneCanReadTheTitleOnAWhitePictureOnAPhone() = checkTitleOnWhite(Device.PhoneOnItsSide)
}
