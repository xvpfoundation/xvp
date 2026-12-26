package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions.CustomActions
import androidx.compose.ui.semantics.SemanticsActions.OnClick
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasProgressBarRangeInfo
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.Ad
import com.xvpfoundation.xvp.Marker
import com.xvpfoundation.xvp.MarkerKind
import com.xvpfoundation.xvp.PauseReason
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.test.SimulatedMedia
import com.xvpfoundation.xvp.ui.Stage.Device
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class PlayerControlsTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    private val back
        get() = stage.button(stage.plural(R.plurals.xvp_seek_back, 10))

    private val forward
        get() = stage.button(stage.plural(R.plurals.xvp_seek_forward, 10))

    private val ring
        get() = rule.onNode(hasProgressBarRangeInfo(ProgressBarRangeInfo.Indeterminate))

    // What there is in which state

    @Test
    fun anEmptyPlayerShowsNothing() {
        val simulation = stage.simulation()
        stage.show { VideoPlayer(simulation.player) }
        stage.wait(1.seconds)
        rule.onAllNodes(hasClickAction()).assertCountEquals(1) // the picture itself, for a screen reader
        ring.assertDoesNotExist()
    }

    @Test
    fun whileItLoadsOneCanStillChangeOnesMind() {
        val player = stage.play(item = SimulatedMedia(loadsIn = 1.minutes)).player
        ring.assertDoesNotExist() // most films are there before one sees it
        stage.wait(1.seconds)
        ring.assertIsDisplayed()
        stage.button(R.string.xvp_position).assertIsNotEnabled()
        back.assertDoesNotExist()
        stage.button(R.string.xvp_pause).performClick()
        stage.wait(1.seconds)
        assertFalse(player.state.value.canPause)
        stage.button(R.string.xvp_play).assertIsDisplayed()
        ring.assertDoesNotExist() // nobody waits any more
    }

    @Test
    fun theButtonInTheMiddlePausesAndPlays() {
        val player = stage.play().player
        stage.button(R.string.xvp_pause).performClick()
        assertIs<PlaybackStatus.Paused>(player.state.value.status)
        stage.button(R.string.xvp_pause).assertDoesNotExist()
        stage.button(R.string.xvp_play).performClick()
        assertTrue(player.state.value.isPlaying)
        stage.button(R.string.xvp_pause).assertIsDisplayed()
    }

    @Test
    fun aShortWaitShowsNoRing() {
        val simulation = stage.play()
        simulation.stall()
        stage.wait(10.seconds)
        ring.assertDoesNotExist()
        stage.wait(1.seconds)
        ring.assertIsDisplayed()
        simulation.recover()
        stage.wait(1.seconds)
        ring.assertDoesNotExist()
    }

    @Test
    fun whenTheNetworkIsGoneItSaysSo() {
        val simulation = stage.play(device = Device.Tablet)
        simulation.disconnect()
        stage.wait(11.seconds)
        stage.words(R.string.xvp_connecting).assertIsDisplayed()
        simulation.recover()
        stage.wait(1.seconds)
        stage.words(R.string.xvp_connecting).assertDoesNotExist()
    }

    @Test
    fun anotherAppCanHoldTheSound() {
        val simulation = stage.play()
        simulation.interrupt(PauseReason.OtherApp)
        rule.waitForIdle()
        stage.button(R.string.xvp_play).assertIsDisplayed()
        simulation.endInterruption()
        rule.waitForIdle()
        stage.button(R.string.xvp_pause).assertIsDisplayed()
    }

    @Test
    fun theEndStartsOver() {
        val player = stage.play().player
        player.seekTo(10.minutes)
        stage.wait(1.seconds)
        stage.button(R.string.xvp_replay).performClick()
        stage.wait(2.seconds)
        assertTrue(player.state.value.isPlaying)
        assertEquals(2.seconds, stage.position(player))
    }

    @Test
    fun aFailureSaysWhatToDo() {
        val simulation = stage.play()
        simulation.player.seekTo(1.minutes)
        stage.wait(1.seconds)
        simulation.fail(XvpException.Network())
        rule.waitForIdle()
        rule.onNodeWithText(XvpException.Network().userMessage(rule.activity)).assertIsDisplayed()
        stage.button(R.string.xvp_play).assertDoesNotExist()
        stage.words(R.string.xvp_try_again).performClick()
        stage.wait(1.seconds)
        assertTrue(simulation.player.state.value.isPlaying)
        assertTrue(simulation.player.position() >= 1.minutes)
        stage.words(R.string.xvp_try_again).assertDoesNotExist()
    }

    @Test
    fun whatCannotBeTriedAgainHasNoButtonForIt() {
        val simulation = stage.play()
        val error = XvpException.Unsupported()
        assertFalse(error.canRetry)
        simulation.fail(error)
        rule.waitForIdle()
        rule.onNodeWithText(error.userMessage(rule.activity)).assertIsDisplayed()
        stage.words(R.string.xvp_try_again).assertDoesNotExist()
    }

    // The buttons

    @Test
    fun theSidesGoTenSeconds() {
        val player = stage.play().player
        player.pause()
        forward.performClick()
        forward.performClick()
        back.performClick()
        assertEquals(10.seconds, stage.position(player))
    }

    @Test
    fun theyGoAsFarAsTheAppWants() {
        val player = stage.play(input = PlayerInput(seekStep = 30.seconds)).player
        player.pause()
        stage.button(stage.plural(R.plurals.xvp_seek_forward, 30)).performClick()
        assertEquals(30.seconds, stage.position(player))
    }

    @Test
    fun anAppCanLeaveThemOut() {
        stage.play(input = PlayerInput(seekStep = Duration.ZERO))
        stage.button(R.string.xvp_pause).assertIsDisplayed()
        stage.button(stage.plural(R.plurals.xvp_seek_forward, 0)).assertDoesNotExist()
        forward.assertDoesNotExist()
    }

    @Test
    fun aQueueHasButtonsForTheOtherItems() {
        val player = stage.play(listOf(Films.house, Films.river)).player
        stage.button(R.string.xvp_next).assertIsEnabled().performClick()
        assertEquals(1, player.state.value.queue.index)
        stage.button(R.string.xvp_next).assertIsNotEnabled()
        stage.button(R.string.xvp_previous).performClick()
        assertEquals(0, player.state.value.queue.index)
    }

    @Test
    fun oneItemHasNoSuchButtons() {
        stage.play()
        stage.button(R.string.xvp_next).assertDoesNotExist()
        stage.button(R.string.xvp_previous).assertDoesNotExist()
    }

    @Test
    fun aMutedPlayerHasAWayBackToTheSound() {
        val player = stage.play().player
        stage.button(R.string.xvp_unmute).assertDoesNotExist()
        player.setMuted(true)
        stage.button(R.string.xvp_unmute).performClick()
        assertFalse(player.state.value.isMuted)
    }

    @Test
    fun theButtonForTheFullScreenIsForTheApp() {
        var clicks = 0
        stage.play(onFullscreenClick = { clicks++ })
        stage.button(R.string.xvp_enter_fullscreen).performClick()
        assertEquals(1, clicks)
    }

    @Test
    fun withoutAFullScreenThereIsNoButton() {
        stage.play(onFullscreenClick = null)
        stage.button(R.string.xvp_enter_fullscreen).assertDoesNotExist()
    }

    // Live

    @Test
    fun aLiveStreamHasAWayToTheEdge() {
        val player = stage.play(listOf(Films.river), SimulatedMedia(duration = null)).player
        stage.words(R.string.xvp_live).assertIsDisplayed()
        forward.assertIsNotEnabled()
        player.seekBy((-90).seconds)
        stage.wait(1.seconds)
        stage.words(R.string.xvp_live).assertDoesNotExist()
        forward.assertIsEnabled()
        stage.words(R.string.xvp_go_live).performClick()
        stage.wait(1.seconds)
        stage.words(R.string.xvp_live).assertIsDisplayed()
    }

    // Offers

    @Test
    fun anAdSaysWhichItIsAndCanBeSkipped() {
        val simulation = stage.play()
        simulation.showAd(Ad("ad", index = 0, count = 2))
        rule.waitForIdle()
        stage.words(R.string.xvp_ad_of, 1, 2).assertIsDisplayed()
        stage.words(R.string.xvp_skip_ad).assertDoesNotExist()
        stage.button(R.string.xvp_position).assertIsNotEnabled()
        stage.button(R.string.xvp_settings).assertDoesNotExist()
        back.assertDoesNotExist()

        simulation.showAd(Ad("ad", index = 0, count = 2, canSkip = true))
        rule.waitForIdle()
        stage.words(R.string.xvp_skip_ad).performClick()
        rule.waitForIdle()
        assertNull(simulation.player.state.value.ad)
        stage.words(R.string.xvp_skip_ad).assertDoesNotExist()
        stage.button(R.string.xvp_position).assertIsEnabled()
    }

    @Test
    fun anAdAlwaysSaysThatItIsOne() {
        stage.play().showAd(Ad("ad", index = 1, count = 2))
        stage.wait(4.seconds)
        assertFalse(stage.controls.isVisible)
        stage.words(R.string.xvp_ad_of, 2, 2).assertIsDisplayed()
    }

    @Test
    fun theNoticeOfAFilmWithoutSoundLeavesTheButtonsFree() {
        val item = SimulatedMedia(tracks = Tracks(video = Films.tracks.video, unsupported = Films.tracks.audio))
        stage.play(item = item, fontScale = 2f)
        stage.wait(1.seconds)
        val notice = stage.words(R.string.xvp_no_sound).getBoundsInRoot()
        val pause = stage.button(R.string.xvp_pause).getBoundsInRoot()
        assertTrue(notice.bottom + 10.dp <= (pause.top + pause.bottom) / 2 - 12.dp, "$notice above $pause")
    }

    @Test
    fun theSmallestPlayerSaysItWithAnIcon() {
        val item = SimulatedMedia(tracks = Tracks(video = Films.tracks.video, unsupported = Films.tracks.audio))
        stage.play(item = item, device = Device.Tile)
        stage.wait(1.seconds)
        stage.words(R.string.xvp_no_sound).assertDoesNotExist()
        val notice = stage.button(R.string.xvp_no_sound).assertIsDisplayed().getBoundsInRoot()
        val pause = stage.button(R.string.xvp_pause).getBoundsInRoot()
        assertTrue(notice.bottom + 10.dp <= (pause.top + pause.bottom) / 2 - 12.dp, "$notice above $pause")
    }

    @Test
    fun aFilmWithoutItsSoundSaysSoForAWhile() {
        val tracks = Tracks(video = Films.tracks.video, unsupported = Films.tracks.audio)
        stage.play(item = SimulatedMedia(tracks = tracks))
        stage.wait(1.seconds)
        stage.words(R.string.xvp_no_sound).assertIsDisplayed()
        stage.wait(7.seconds)
        stage.words(R.string.xvp_no_sound).assertDoesNotExist()
    }

    @Test
    fun oneAdAloneHasNoNumber() {
        stage.play().showAd(Ad("ad", index = 0, count = 1))
        rule.waitForIdle()
        stage.words(R.string.xvp_ad).assertIsDisplayed()
    }

    @Test
    fun anIntroCanBeSkipped() {
        val player = stage.play().player
        player.seekTo(31.seconds)
        stage.wait(1.seconds)
        stage.words(R.string.xvp_skip_intro).performClick()
        rule.waitForIdle()
        assertEquals(90.seconds, stage.position(player))
        stage.wait(1.seconds)
        stage.words(R.string.xvp_skip_intro).assertDoesNotExist()
    }

    @Test
    fun theOfferGoesAndComesBackWithTheControls() {
        val player = stage.play().player
        player.seekTo(31.seconds)
        stage.wait(8.seconds)
        assertFalse(stage.controls.isVisible)
        stage.words(R.string.xvp_skip_intro).assertIsDisplayed()
        stage.wait(3.seconds)
        stage.words(R.string.xvp_skip_intro).assertDoesNotExist()
        rule.runOnIdle { stage.controls.show() }
        stage.wait(1.seconds)
        stage.words(R.string.xvp_skip_intro).assertIsDisplayed()
    }

    @Test
    fun creditsLeadToTheNextItem() {
        val credits = listOf(Marker(MarkerKind.Credits, 9.minutes))
        val items = listOf(Films.house.copy(markers = credits), Films.river.copy(markers = credits))
        val player = stage.play(items).player
        player.seekTo(9.minutes + 1.seconds)
        stage.wait(1.seconds)
        stage.words(R.string.xvp_skip_credits).performClick()
        stage.wait(1.seconds)
        assertEquals(1, player.state.value.queue.index)

        player.seekTo(9.minutes + 1.seconds)
        stage.wait(1.seconds)
        stage.words(R.string.xvp_skip_credits).performClick()
        stage.wait(1.seconds)
        assertEquals(PlaybackStatus.Ended, player.state.value.status)
    }

    // What everybody needs

    @Test
    fun hiddenControlsAreNotThere() {
        stage.play()
        stage.wait(4.seconds)
        rule.onAllNodes(hasClickAction()).assertCountEquals(1) // the picture itself, for a screen reader
        stage.button(R.string.xvp_show_controls).performSemanticsAction(OnClick)
        stage.wait(1.seconds)
        stage.button(R.string.xvp_pause).assertIsDisplayed()
    }

    @Test
    fun aScreenReaderFindsTheGesturesAsActions() {
        val player = stage.play().player
        player.pause()
        val picture = stage.button(R.string.xvp_hide_controls)
        val actions = picture.fetchSemanticsNode().config[CustomActions]
        assertEquals(listOf("Back 10 seconds", "Forward 10 seconds"), actions.map { it.label })
        rule.runOnIdle { assertTrue(actions.last().action()) }
        assertEquals(10.seconds, stage.position(player))
        picture.performSemanticsAction(OnClick)
        stage.button(R.string.xvp_show_controls).assertExists()
    }

    @Test
    fun everythingToTouchIsLargeAndHasANameAndARole() {
        val simulation = stage.play(listOf(Films.house, Films.river))
        simulation.player.setMuted(true)
        simulation.player.seekTo(31.seconds)
        stage.wait(1.seconds)
        val nodes = rule.onAllNodes(hasClickAction()).fetchSemanticsNodes()
        assertTrue(nodes.size > 10, "${nodes.size}")
        val least = with(rule.density) { 48.dp.toPx() } - 0.5f
        for (node in nodes) {
            val spoken = node.config.getOrNull(SemanticsProperties.ContentDescription)
            val name = spoken ?: checkNotNull(node.config.getOrNull(SemanticsProperties.Text)) { "${node.config}" }
            assertTrue(node.touchBoundsInRoot.width >= least, "$name is ${node.touchBoundsInRoot}")
            assertTrue(node.touchBoundsInRoot.height >= least, "$name is ${node.touchBoundsInRoot}")
            assertEquals(Role.Button, node.config[SemanticsProperties.Role], "$name")
        }
    }

    @Test
    fun theTitleGivesWayToTheWordsOnlyWhereThereIsNoRoom() {
        val player = stage.simulation().player
        player.play(listOf(Films.house))
        var isUpright by mutableStateOf(false)
        stage.show { VideoPlayer(player, if (isUpright) Modifier.fillMaxSize() else Modifier.fillMaxWidth()) }
        stage.wait(500.milliseconds)
        player.selectSubtitles(Films.tracks.subtitles[0])
        stage.wait(500.milliseconds)
        rule.onNodeWithText("The house at the river").assertDoesNotExist()
        isUpright = true
        stage.wait(500.milliseconds)
        rule.onNodeWithText("The house at the river").assertIsDisplayed()
    }

    @Test
    fun theTitleIsAHeading() {
        stage.play()
        rule.onNodeWithText("The house at the river").assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
    }

    @Test
    fun inArabicButtonsStayWhereTheyAre() {
        stage.play(device = Device.PhoneOnItsSide, language = "ar")
        val title = rule.onNodeWithText("The house at the river").getBoundsInRoot()
        val screen = rule.onNodeWithTag(Stage.TAG).getBoundsInRoot()
        assertTrue(title.right > screen.right - 40.dp, "$title in $screen")
        assertTrue(back.getBoundsInRoot().right < forward.getBoundsInRoot().left)
        assertTrue(
            stage.button(R.string.xvp_settings).getBoundsInRoot().right <=
                stage.button(R.string.xvp_enter_fullscreen).getBoundsInRoot().left
        )
    }

    @Test
    fun anOfferIsAsFarFromTheEdgeAsTheButtonsUnderItInEveryLanguage() {
        val player = stage.play(device = Device.PhoneOnItsSide, language = "ar").player
        player.seekTo(31.seconds)
        stage.wait(1.seconds)
        val offer = rule.onNode(hasText(stage.text(R.string.xvp_skip_intro))).getBoundsInRoot()
        val screen = rule.onNodeWithTag(Stage.TAG).getBoundsInRoot()
        assertEquals(24f, (screen.right - offer.right).value, 1f)
    }

    @Test
    fun theEndOfThePlayerIsTheEndOfTheControls() {
        val simulation = stage.play()
        simulation.player.close()
        stage.wait(1.seconds)
        rule.onAllNodes(hasClickAction()).assertCountEquals(1) // the picture itself, for a screen reader
        ring.assertDoesNotExist()
    }
}
