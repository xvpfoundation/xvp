package com.xvpfoundation.xvp.test

import com.xvpfoundation.xvp.Media
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest

/** What the documentation shows, word for word. */
@OptIn(ExperimentalCoroutinesApi::class)
class ExamplesTest {

    @Test
    fun theNextEpisodeBeginsByItself() = runTest {
        val simulation = PlayerSimulation(this) { SimulatedMedia(duration = 30.minutes) }
        val player = simulation.player
        player.play(listOf(Media("one"), Media("two")))

        advanceTimeBy(31.minutes)

        assertEquals("two", player.state.value.media?.id)
        assertTrue(player.position() in 58.seconds..61.seconds)
    }

    @Test
    fun aLostConnectionShowsASpinnerAndNoError() = runTest {
        val simulation = PlayerSimulation(this)
        simulation.player.play(Media("film"))
        assertTrue(simulation.player.awaitReady())

        simulation.disconnect()
        advanceTimeBy(5.minutes) // a long tunnel

        assertTrue(simulation.player.state.value.isWaiting)
        assertNull(simulation.player.state.value.error)
    }
}
