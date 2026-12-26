package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertSame

class PlayerStateTest {

    @Test
    fun theStatusSaysWhatToShow() {
        val error = XvpException.Network()
        val table =
            listOf(
                // status, isPlaying, canPause, isWaiting
                Row(PlaybackStatus.Idle, isPlaying = false, canPause = false, isWaiting = false),
                Row(PlaybackStatus.Loading, isPlaying = false, canPause = true, isWaiting = true),
                Row(PlaybackStatus.Playing, isPlaying = true, canPause = true, isWaiting = false),
                Row(PlaybackStatus.Buffering, isPlaying = false, canPause = true, isWaiting = true),
                Row(PlaybackStatus.Reconnecting(3), isPlaying = false, canPause = true, isWaiting = true),
                Row(PlaybackStatus.Interrupted(PauseReason.OtherApp), false, canPause = false, isWaiting = false),
                Row(PlaybackStatus.Paused(), isPlaying = false, canPause = false, isWaiting = false),
                Row(PlaybackStatus.Ended, isPlaying = false, canPause = false, isWaiting = false),
                Row(PlaybackStatus.Failed(error), isPlaying = false, canPause = false, isWaiting = false),
            )
        for (row in table) {
            val state = PlayerState(row.status)
            assertEquals(row, Row(state.status, state.isPlaying, state.canPause, state.isWaiting))
            assertSame(if (row.status is PlaybackStatus.Failed) error else null, state.error)
        }
    }

    @Test
    fun anEmptyPlayerHasNothing() {
        val state = PlayerState()
        assertEquals(PlaybackStatus.Idle, state.status)
        assertNull(state.media)
        assertNull(state.error)
        assertEquals(1f, state.speed)
        assertEquals(1f, state.volume)
        assertEquals(PlaybackPreferences(), state.preferences)
    }

    @Test
    fun theMediaIsTheOneOfTheQueue() {
        val queue = PlaybackQueue(listOf(Media("one"), Media("two")), index = 1)
        assertSame(queue.items[1], PlayerState(queue = queue).media)
    }

    private data class Row(
        val status: PlaybackStatus,
        val isPlaying: Boolean,
        val canPause: Boolean,
        val isWaiting: Boolean,
    )
}
