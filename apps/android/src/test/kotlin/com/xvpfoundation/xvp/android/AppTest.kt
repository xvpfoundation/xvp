package com.xvpfoundation.xvp.android

import android.content.ActivityNotFoundException
import android.content.Intent
import android.view.View
import androidx.activity.compose.LocalActivityResultRegistryOwner
import androidx.activity.result.ActivityResultRegistry
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.semantics.SemanticsActions.RequestFocus
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.pressKey
import androidx.core.app.ActivityOptionsCompat
import androidx.core.net.toUri
import androidx.test.core.app.ApplicationProvider
import com.xvpfoundation.xvp.AccessProblem
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.downloads.Downloads
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowToast

private const val Phone = "w411dp-h891dp-port-xhdpi"

@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = Phone)
class AppTest {
    @get:Rule val stage = Stage()
    private val rule = stage.rule

    /** What the picker and the question for a permission answer. */
    private val answers = mutableListOf<Any?>()
    private val registry =
        object : ActivityResultRegistry(), ActivityResultRegistryOwner {
            override val activityResultRegistry = this

            override fun <I, O> onLaunch(
                requestCode: Int,
                contract: ActivityResultContract<I, O>,
                input: I,
                options: ActivityOptionsCompat?,
            ) {
                val answer = answers.removeFirst()
                if (answer is Exception) throw answer
                dispatchResult(requestCode, answer)
            }
        }

    private fun show(sent: Intent? = null) = rule.setContent { TestedApp(sent) }

    @Composable
    private fun TestedApp(sent: Intent? = null) =
        CompositionLocalProvider(LocalActivityResultRegistryOwner provides registry) { stage.Shown(sent) }

    private fun openFilm() {
        rule.onNodeWithText("Night Signal").performClick()
        stage.wait(1.seconds)
    }

    private fun scrollTo(text: String) = rule.onNode(hasScrollToNodeAction()).performScrollToNode(hasText(text))

    @Test
    @Config(qualifiers = "ar-$Phone")
    fun theHomeScreenFollowsArabic() {
        show()
        rule.onNodeWithText("فتح ملف").assertExists()
        rule.onNodeWithText("فتح رابط").performClick()
        rule.onNodeWithText("إلغاء").performClick()
        assertEquals(View.LAYOUT_DIRECTION_RTL, rule.activity.resources.configuration.layoutDirection)
    }

    @Test
    fun theFilmInTheAppPlaysAfterOneTap() {
        show()
        openFilm()
        assertTrue(stage.player.state.value.isPlaying)
        assertEquals("Night Signal", stage.player.state.value.metadata.title)
    }

    @Test
    fun aFilmThatWasClosedIsFirstAtHome() {
        show()
        openFilm()
        rule.onNodeWithContentDescription("Back").performClick()
        stage.wait(1.seconds)
        rule.onNodeWithText("Go on").assertExists()
        assertNull(stage.player.state.value.media) // the player went with its screen
        assertEquals("Night Signal", stage.library.entries.value.single().name)
    }

    @Test
    fun whatNeverPlaysIsNotInTheList() {
        stage.problem = XvpException.Http(404)
        show(Intent(Intent.ACTION_VIEW, "https://example.com/a.mp4".toUri()))
        stage.wait(1.seconds)
        assertNotNull(stage.player.state.value.error)
        assertTrue(stage.library.entries.value.isEmpty())
    }

    @Test
    fun aLinkFromAnotherAppPlaysAtOnce() {
        show(Intent(Intent.ACTION_VIEW, "https://example.com/a.mp4".toUri()))
        stage.wait(1.seconds)
        assertEquals("https://example.com/a.mp4", stage.player.state.value.media?.uri)
    }

    @Test
    fun aFilmGoesOnWhereItWasAfterTheProcessHasEnded() {
        val tester = StateRestorationTester(rule)
        tester.setContent { TestedApp() }
        openFilm()
        stage.player.seekTo(4.minutes)
        stage.wait(1.seconds)
        rule.onNodeWithContentDescription("Full screen").performClick()

        tester.emulateSavedInstanceStateRestore()
        stage.wait(1.seconds)

        assertEquals(2, stage.simulations.size)
        assertTrue(stage.player.state.value.isPlaying)
        assertTrue(rule.runOnIdle { stage.player.position() } in 4.minutes..5.minutes)
        rule.onNodeWithContentDescription("Exit full screen").assertExists()
    }

    @Test
    fun backLeavesTheDetailsThenTheFullScreenAndThenTheFilm() {
        show()
        openFilm()
        rule.onNodeWithContentDescription("Full screen").performClick()
        rule.onNodeWithText("Statistics").assertDoesNotExist()
        rule.onNodeWithContentDescription("Details").performClick()
        scrollTo("Statistics")

        stage.goBack()
        rule.onNodeWithText("Statistics").assertDoesNotExist()
        rule.onNodeWithContentDescription("Exit full screen").assertExists()
        stage.goBack()
        rule.onNodeWithContentDescription("Full screen").assertExists()
        stage.goBack()
        rule.onNodeWithText("Open file").assertExists()
    }

    @Test
    @Config(qualifiers = "w960dp-h540dp-land-television-xhdpi")
    fun aTvNeedsNothingButItsRemoteControl() {
        fun press(key: Key) {
            rule.onRoot().performKeyInput { pressKey(key) }
            stage.wait(1.seconds)
        }
        show()
        rule.onNode(isFocused()).assert(hasText("Night Signal"))
        press(Key.DirectionCenter)
        assertTrue(stage.player.state.value.isPlaying)

        rule.onNodeWithContentDescription("Details").performSemanticsAction(RequestFocus)
        press(Key.DirectionCenter)
        rule.onNode(isFocused()).assert(hasText("Add subtitles"))
        press(Key.DirectionDown)
        press(Key.DirectionDown)
        press(Key.DirectionCenter)
        rule.onNodeWithText("2:00   The keeper").assertIsSelected()
        stage.goBack()
        rule.onNode(hasText("Add subtitles")).assertDoesNotExist()
        press(Key.MediaPause) // comes to the film again
        assertFalse(stage.player.state.value.canPause)

        stage.goBack() // the controls
        stage.goBack()
        rule.onNode(isFocused()).assert(hasText("Night Signal")) // now below "Go on"
    }

    @Test
    @Config(qualifiers = "w891dp-h411dp-land-xhdpi")
    fun aPhoneOnItsSideShowsOnlyTheFilm() {
        show()
        openFilm()
        rule.onNodeWithText("Statistics").assertDoesNotExist()
        rule.onNodeWithContentDescription("Full screen").assertDoesNotExist() // who has turned it turns it back
    }

    @Test
    fun aChapterAndASoundAreOneTapAway() {
        show()
        openFilm()
        scrollTo("2:00   The keeper")
        rule.onNodeWithText("2:00   The keeper").performClick()
        stage.wait(1.seconds)
        rule.onNodeWithText("2:00   The keeper").assertIsSelected()
        scrollTo("Arabic")
        rule.onNodeWithText("English, 5.1").assertIsSelected()
        rule.onNodeWithText("English, 5.1").assertExists()
        stage.player.selectAudio(stage.player.state.value.tracks.audio[1])
        stage.wait(1.seconds)
        rule.onNodeWithText("English, 5.1").assertIsNotSelected()
    }

    @Test
    fun soundGoesOnWithoutTheAppIfTheViewerWantsIt() {
        val android = shadowOf(ApplicationProvider.getApplicationContext<PlayerApplication>())
        show()
        openFilm()
        assertNull(android.nextStartedService)
        scrollTo("Sound in the background")
        rule.onNodeWithText("Sound in the background").performClick()
        stage.wait(1.seconds)
        assertEquals("com.xvpfoundation.xvp.session.PlaybackService", android.nextStartedService?.component?.className)
    }

    private fun addSubtitles() {
        Robolectric.setupContentProvider(FilesOfAnotherApp::class.java, "files")
        answers += "content://files/1".toUri()
        rule.onNodeWithText("Add subtitles").performClick()
        stage.wait(1.seconds)
    }

    @Test
    fun subtitlesFromAFileAppearAtOnce() {
        show()
        openFilm()
        stage.player.seekTo(4.minutes)
        addSubtitles()
        assertEquals("Night Signal.de", stage.player.state.value.tracks.currentSubtitles?.label)
        assertTrue(stage.player.state.value.isPlaying)
        assertTrue(rule.runOnIdle { stage.player.position() } in 4.minutes..5.minutes)
    }

    @Test
    fun whoAddsAFileWithoutSubtitlesHearsOfIt() {
        show()
        openFilm()
        addSubtitles()
        val file = checkNotNull(stage.player.state.value.media).subtitles.single()
        stage.simulations.last().failSubtitles(file, XvpException.Unsupported())
        stage.wait(1.seconds)
        assertEquals("No subtitles can be read from “Night Signal.de”.", ShadowToast.getTextOfLatestToast())
        assertTrue(stage.player.state.value.isPlaying)
    }

    @Test
    fun aTvWithoutAnAppForFilesSaysSo() {
        show()
        openFilm()
        answers += ActivityNotFoundException()
        rule.onNodeWithText("Add subtitles").performClick()
        stage.wait(1.seconds)
        assertEquals("This device has no app that shows files.", ShadowToast.getTextOfLatestToast())
    }

    @Test
    fun aFilmFromAServerCanBeTakenAlong() {
        fun awaitButton(text: String) = rule.waitUntil(5000) { rule.onAllNodes(hasText(text)).fetchSemanticsNodes().isNotEmpty() }
        show(Intent(Intent.ACTION_VIEW, "https://example.com/a.mp4".toUri()))
        stage.wait(1.seconds)
        answers += true // it may show notifications
        rule.onNodeWithText("Download").performClick()
        assertTrue(answers.isEmpty())
        awaitButton("Pause the download (0 %)")
        rule.onNodeWithText("Pause the download (0 %)").performClick()
        awaitButton("Go on with the download")
        stage.goBack()
        rule.onNode(hasScrollToNodeAction()).performScrollToNode(hasText("Paused at 0 %"))
        rule.onNodeWithText("Downloads").assertExists()
    }

    /** The look into it takes the way of the player, which passes the disk. */
    @Test
    fun whetherAStreamIsAPlaylistIsAskedWhereItPlays() {
        val asked = CopyOnWriteArrayList<String>()
        val upstream = MediaLoader { request, sink ->
            asked += request.uri
            sink.respond(404)
        }
        val context = ApplicationProvider.getApplicationContext<PlayerApplication>()
        stage.downloads = Downloads(context, upstream, directory = context.cacheDir)
        show(Intent(Intent.ACTION_VIEW, "https://example.com/a.m3u8".toUri()))
        rule.waitUntil(5000) { stage.player.state.value.media != null }
        assertEquals(listOf("https://example.com/a.m3u8"), asked)
    }

    @Test
    fun aFilmInTheAppNeedsNoDownload() {
        show()
        openFilm()
        rule.onNodeWithText("Download").assertDoesNotExist()
    }

    @Test
    fun aServerAtHomePlaysOnceTheViewerAllowsIt() {
        show()
        openFilm()
        answers += true
        stage.simulations.last().fail(XvpException.Blocked(AccessProblem.LocalNetwork))
        stage.wait(1.seconds)
        assertTrue(answers.isEmpty())
        assertTrue(stage.player.state.value.isPlaying)
    }

    @Test
    fun anotherFilmComesIntoTheSamePlayer() {
        val sent = mutableStateOf<Intent?>(null)
        rule.setContent { TestedApp(sent.value) }
        openFilm()
        sent.value = Intent(Intent.ACTION_VIEW, "https://example.com/a.mp4".toUri())
        stage.wait(1.seconds)
        assertEquals(1, stage.simulations.size)
        assertEquals(listOf("https://example.com/a.mp4"), stage.player.state.value.queue.items.map(Media::id))
        assertFalse(stage.player.state.value.isWaiting)
    }
}
