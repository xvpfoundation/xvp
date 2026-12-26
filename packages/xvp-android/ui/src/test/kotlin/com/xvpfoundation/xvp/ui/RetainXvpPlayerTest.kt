package com.xvpfoundation.xvp.ui

import android.content.Context
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.VerticalPager
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalInspectionMode
import androidx.compose.ui.test.junit4.StateRestorationTester
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.SubtitleFile
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotSame
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class RetainXvpPlayerTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    /** All that were made. */
    private val players = mutableListOf<XvpPlayer>()
    private var item = SimulatedMedia()
    private val create = { context: Context ->
        assertSame(context.applicationContext, context)
        stage.simulation { item }.player.also { players += it }
    }

    private lateinit var player: XvpPlayer

    /** What each player had when it was composed for the first time. */
    private val beginnings = mutableListOf<PlayerState>()

    @Composable
    private fun Begin(player: XvpPlayer) {
        val _ = remember(player) { player.state.value.also { beginnings += it } }
        this.player = player
    }

    private var media by mutableStateOf(Films.house)
    private var items by mutableStateOf<List<Media>?>(listOf(Films.house, Films.river))
    private var playing by mutableStateOf(true)

    private val state: PlayerState
        get() = rule.runOnIdle { player.state.value }

    private fun show(content: @Composable () -> Unit) {
        rule.setContent(content)
        stage.wait(1.seconds)
    }

    /** What a rotation does: another activity shows the same. */
    private fun rotate(content: @Composable () -> Unit) {
        rule.activityRule.scenario.recreate()
        show(content)
    }

    @Composable
    private fun One() {
        Begin(retainXvpPlayer(media, playing, create))
    }

    @Composable
    private fun Many() {
        Begin(retainXvpPlayer(items, playing = playing, create = create))
    }

    @Test
    fun theFirstFrameAlreadyHasTheFilm() {
        val process = StateRestorationTester(rule)
        process.setContent { Many() }
        val first = beginnings.single()
        assertEquals(PlaybackStatus.Loading, first.status)
        assertEquals("The house at the river", first.metadata.title)
        assertTrue(first.canPause)
        stage.wait(1.seconds)
        player.skipTo(1)
        player.seekTo(3.minutes)
        player.pause()
        stage.wait(1.seconds)

        process.emulateSavedInstanceStateRestore()
        val second = beginnings.last()
        assertEquals(2, beginnings.size)
        assertEquals(1, second.queue.index)
        assertEquals("River", second.metadata.title)
        assertFalse(second.canPause)
    }

    @Test
    fun subtitlesThatTheViewerHasAddedAreStillThereInTheNextProcess() {
        val process = StateRestorationTester(rule)
        process.setContent { Many() }
        val own = SubtitleFile("content://files/mine", language = "de", label = "Mine")
        player.addSubtitles(own)
        stage.wait(1.seconds)
        // The server gives its own ones another address each time.
        val fresh = SubtitleFile("https://films.example/en?key=2", language = "en")
        items = items?.map { it.copy(subtitles = listOf(fresh)) }

        process.emulateSavedInstanceStateRestore()
        val (house, river) = beginnings.last().queue.items
        assertEquals(listOf(fresh, own), house.subtitles)
        assertEquals(listOf(fresh), river.subtitles)
    }

    @Test
    fun aListThatTheAppDoesNotKnowYetChangesNothing() {
        val content = @Composable { Many() }
        show(content)
        player.seekTo(1.minutes)
        val films = items
        items = null // a new screen, which asks its server again
        rotate(content)
        assertTrue(state.isPlaying)
        assertTrue(player.position() >= 1.minutes)
        items = films
        stage.wait(1.seconds)
        assertTrue(state.isPlaying)
        assertTrue(player.position() >= 1.minutes)
        assertEquals(1, players.size)
    }

    @Test
    fun anEmptyListStopsIt() {
        show { Many() }
        items = emptyList()
        stage.wait(1.seconds)
        assertEquals(PlaybackStatus.Idle, state.status)
        items = listOf(Films.river)
        stage.wait(1.seconds)
        assertTrue(state.isPlaying)
    }

    @Test
    fun oneItemCanComeLaterToo() {
        var film by mutableStateOf<Media?>(null)
        show { Begin(retainXvpPlayer(film, playing = true, create)) }
        assertEquals(PlaybackStatus.Idle, state.status)
        film = Films.house
        stage.wait(1.seconds)
        assertTrue(state.isPlaying)
        film = null
        stage.wait(1.seconds)
        assertTrue(state.isPlaying)
    }

    @Test
    fun aRotationChangesNothing() {
        val content = @Composable { One() }
        show(content)
        player.seekTo(1.minutes)
        player.pause()
        val before = player
        rotate(content)
        assertSame(before, player)
        assertEquals(1, players.size)
        assertFalse(state.canPause) // also if the app says that it should play
        assertEquals(1.minutes, stage.position(player))
        player.play()
        stage.wait(5.seconds)
        rotate(content)
        assertTrue(state.isPlaying)
        assertTrue(player.position() > 1.minutes + 5.seconds)
    }

    @Test
    fun theEndOfTheProcessLosesNothing() {
        val process = StateRestorationTester(rule)
        process.setContent { Many() }
        stage.wait(1.seconds)
        player.skipTo(1)
        player.seekTo(3.minutes)
        player.pause()
        stage.wait(1.seconds)
        val before = player
        process.emulateSavedInstanceStateRestore()
        stage.wait(1.seconds)
        assertNotSame(before, player)
        assertEquals(PlaybackStatus.Idle, before.state.value.status) // nobody forgets to close it
        assertEquals(1, state.queue.index)
        assertEquals(3.minutes, stage.position(player))
        assertFalse(state.canPause)

        player.play()
        stage.wait(1.seconds)
        process.emulateSavedInstanceStateRestore()
        stage.wait(1.seconds)
        assertTrue(state.isPlaying)
        assertEquals(listOf(null, null), state.queue.items.map { it.start }.map { it?.takeIf { at -> at < 3.minutes } })
    }

    @Test
    fun itWaitsForTheListAlsoAfterTheEndOfTheProcess() {
        val process = StateRestorationTester(rule)
        var items: List<Media>? = listOf(Films.house, Films.river) // no state, or the screen that ends sees it change
        var loads by mutableStateOf(0)
        process.setContent {
            check(loads >= 0)
            player = retainXvpPlayer(items, playing = true, create = create)
        }
        stage.wait(1.seconds)
        player.skipTo(1)
        player.seekTo(3.minutes)
        stage.wait(1.seconds)
        items = null
        process.emulateSavedInstanceStateRestore()
        stage.wait(1.seconds)
        assertEquals(PlaybackStatus.Idle, state.status)
        process.emulateSavedInstanceStateRestore() // and once more before the list has come
        stage.wait(1.seconds)
        items = listOf(Media("https://example.com/new.mp4"), Films.house, Films.river)
        loads++
        stage.wait(1.seconds)
        assertEquals(2, state.queue.index)
        assertTrue(player.position() >= 3.minutes)
        assertTrue(state.isPlaying)
    }

    @Test
    fun whatHasEndedStartsOver() {
        val process = StateRestorationTester(rule)
        process.setContent { One() }
        stage.wait(1.seconds)
        player.seekTo(10.minutes)
        stage.wait(1.seconds)
        assertEquals(PlaybackStatus.Ended, state.status)
        process.emulateSavedInstanceStateRestore()
        stage.wait(1.seconds)
        assertTrue(player.position() < 5.seconds)
    }

    @Test
    fun itClosesWithItsPlace() {
        var isThere by mutableStateOf(true)
        show { if (isThere) One() }
        assertTrue(state.isPlaying)
        isThere = false
        assertEquals(PlaybackStatus.Idle, state.status)
    }

    @Test
    fun anotherItemOpensInTheSamePlayer() {
        show { One() }
        val before = player
        media = Films.river
        stage.wait(1.seconds)
        assertSame(before, player)
        assertEquals(Films.river.id, state.media?.id)
        assertTrue(state.isPlaying, "$state")
    }

    @Test
    fun anotherTitleIsNoOtherItem() {
        show { One() }
        player.seekTo(1.minutes)
        media = Films.house.copy(title = "Another title", uri = "https://example.com/token", id = Films.house.id)
        stage.wait(1.seconds)
        assertEquals("Another title", state.metadata.title)
        assertTrue(player.position() >= 1.minutes)
    }

    @Test
    fun itFollowsTheWishOfTheAppAndThatOfTheViewer() {
        playing = false
        var other by mutableStateOf(0)
        show {
            check(other >= 0) // composes it again
            One()
        }
        assertFalse(state.canPause)
        playing = true
        assertTrue(state.canPause)
        rule.runOnIdle { player.pause() } // the viewer
        other++
        assertFalse(state.canPause)
        playing = false
        rule.waitForIdle()
        playing = true
        assertTrue(state.canPause)
    }

    @Test
    fun aNewListKeepsWhatPlays() {
        show { Many() }
        player.seekTo(1.minutes)
        items = listOf(Films.river, Films.house)
        stage.wait(1.seconds)
        assertEquals(Films.house.id, state.media?.id)
        assertEquals(1, state.queue.index)
        assertTrue(player.position() >= 1.minutes)
    }

    @Test
    fun aListBeginsWhereTheAppSays() {
        show { Begin(retainXvpPlayer(items, index = 1, create = create)) }
        assertEquals(1, state.queue.index)
        assertFalse(state.canPause)
    }

    @Test
    fun inAPagerOnlyOnePagePlays() {
        val pager = PagerState(currentPage = 0) { 5 }
        val films = List(5) { Media("https://example.com/$it.mp4") }
        val shown = mutableMapOf<Int, XvpPlayer>()
        show {
            VerticalPager(pager, Modifier.fillMaxSize(), beyondViewportPageCount = 1) { page ->
                val player = retainXvpPlayer(films[page], playing = page == pager.settledPage, create)
                shown[page] = player
                VideoPlayer(player, Modifier.fillMaxSize(), ContentScale.Crop, controls = {})
            }
        }
        for (page in 0..<5) {
            rule.runOnUiThread { pager.requestScrollToPage(page) }
            stage.wait(1.seconds)
            val playing = rule.runOnIdle { shown.filterValues { it.state.value.canPause }.keys }
            assertEquals(setOf(page), playing)
        }
        assertEquals(PlaybackStatus.Idle, shown.getValue(0).state.value.status) // far away it is closed
    }

    @Test
    fun aPreviewPlaysNothing() {
        show {
            CompositionLocalProvider(LocalInspectionMode provides true) {
                player = retainXvpPlayer(media, playing = true, create = { error("a preview has no decoders") })
            }
        }
        assertEquals("The house at the river", state.metadata.title)
        assertFalse(state.isPlaying)
        assertEquals(3.minutes, player.position())
        assertEquals(Duration.ZERO..10.minutes, player.progress().range)
    }
}
