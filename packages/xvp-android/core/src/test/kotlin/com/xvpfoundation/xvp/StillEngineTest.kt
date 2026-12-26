package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest

/** What a preview shows in the editor, where there is no Android and no Rust. */
@OptIn(InternalXvpApi::class)
class StillEngineTest {

    private val media = Media("film", title = "A film")
    private val state =
        PlayerState(
            status = PlaybackStatus.Paused(),
            queue = PlaybackQueue(listOf(media), index = 0),
            duration = 90.minutes,
            isReady = true,
        )
    private val progress =
        Progress(media, 20.minutes, 0.minutes..90.minutes, buffered = listOf(19.minutes..25.minutes), adPosition = 3.seconds)
    private val cues = listOf(Cue("Hallo", 20.minutes, 21.minutes))

    @Test
    fun itShowsOneMoment() = runTest {
        val player = XvpPlayer(StillEngine(state, progress, cues))
        assertSame(state, player.state.value)
        assertSame(state, player.state.first())
        assertEquals(cues, player.cues.value)
        assertEquals(20.minutes, player.position())
        assertEquals(progress, player.progress())
        assertEquals(progress, player.progress(1.seconds).first())
        assertTrue(player.awaitReady())
    }

    @Test
    fun aLiveStreamStandsStillToo() {
        val live = Progress(media, 20.minutes, 0.minutes..30.minutes, liveEdge = 29.minutes)
        assertEquals(live, XvpPlayer(StillEngine(state, live, cues)).progress())
    }

    /** All buttons of a preview can be pressed. */
    @Test
    fun nothingChangesItAndNothingIsLogged() = runTest {
        val lines = ArrayList<String>()
        withLogger({ _, message, _ -> lines += message }) {
            val player = XvpPlayer(StillEngine(state, progress, cues))
            player.play()
            player.seekTo(5.minutes)
            player.open(Media("other"))
            player.setSpeed(2f)
            player.addOutput().close()
            assertSame(state, player.state.value)
            assertEquals(20.minutes, player.position())
            player.close()
            player.awaitClosed()
            assertSame(state, player.state.value)
        }
        assertEquals(emptyList(), lines)
    }
}
