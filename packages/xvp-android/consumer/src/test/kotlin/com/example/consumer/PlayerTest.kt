package com.example.consumer

import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.time.Duration.Companion.minutes
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

/** An app tests its own code with our simulated player, and with the old Kotlin of this build. */
class PlayerTest {

    @Test
    fun theNextEpisodeBeginsByItself() = runTest {
        val player = PlayerSimulation(this) { SimulatedMedia(duration = 30.minutes) }.player
        player.play(listOf(Media("one"), Media("two")))
        testScheduler.advanceTimeBy(31.minutes)
        assertEquals("two", player.state.value.media?.id)
    }
}
