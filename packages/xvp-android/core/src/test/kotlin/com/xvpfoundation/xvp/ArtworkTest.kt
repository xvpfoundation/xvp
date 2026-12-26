package com.xvpfoundation.xvp

import android.graphics.Bitmap
import kotlin.test.Test
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Which picture belongs to an item: the one that the app names, or else the one in the file. */
@OptIn(InternalXvpApi::class)
@RunWith(RobolectricTestRunner::class)
class ArtworkTest {

    private val inFile = picture()
    private val onServer = mapOf("https://example.com/red" to picture(), "https://example.com/blue" to picture())

    /** A server with pictures, that needs some time for each answer. */
    private inner class Server(engine: PlayerEngine, private val answersIn: Duration) : Wire(engine) {
        override suspend fun artwork(media: Media): Bitmap? {
            delay(answersIn)
            return onServer[media.artwork]
        }
    }

    @Test
    fun theFileHasAPicture() = runTest {
        val simulation = playing(Media("a"))
        simulation.pass(1.seconds)
        assertSame(inFile, simulation.state.metadata.artwork)
    }

    @Test
    fun theAppKnowsThePictureBetterThanTheFile() = runTest {
        val simulation = playing(Media("a", artwork = "https://example.com/red"))
        simulation.pass(1.seconds)
        assertSame(onServer["https://example.com/red"], simulation.state.metadata.artwork)
        assertTrue(simulation.states.none { it.metadata.artwork === inFile })
    }

    /** No matter which of the two is faster. */
    @Test
    fun theFileHelpsOutIfTheServerHasNoPicture() = runTest {
        for (answersIn in listOf(10.milliseconds, 1.seconds)) {
            val simulation = playing(Media("a", artwork = "https://example.com/gone"), answersIn)
            simulation.pass(5.seconds)
            assertSame(inFile, simulation.state.metadata.artwork)
        }
    }

    @Test
    fun anotherAddressIsAnotherPicture() = runTest {
        val simulation = playing(Media("a", artwork = "https://example.com/red"), answersIn = 1.seconds)
        simulation.pass(900.milliseconds)
        simulation.player.updateQueue { queue -> queue.items.map { it.copy(artwork = "https://example.com/blue") } }
        // The answer to the first question comes too late.
        simulation.pass(900.milliseconds)
        assertNull(simulation.state.metadata.artwork)
        simulation.pass(100.milliseconds)
        assertSame(onServer["https://example.com/blue"], simulation.state.metadata.artwork)
        simulation.player.updateQueue { queue -> queue.items.map { it.copy(artwork = null) } }
        simulation.settle()
        assertSame(inFile, simulation.state.metadata.artwork)
    }

    @Test
    fun thePictureGoesWithItsItem() = runTest {
        val simulation = playing(Media("a", artwork = "https://example.com/red"))
        simulation.pass(1.seconds)
        simulation.player.updateQueue { queue -> queue.items + Media("without") }
        simulation.player.next()
        assertNull(simulation.state.metadata.artwork)
        simulation.pass(1.seconds)
        assertNull(simulation.state.metadata.artwork)
        simulation.player.previous()
        simulation.pass(1.seconds)
        assertSame(onServer["https://example.com/red"], simulation.state.metadata.artwork)
    }

    private fun picture(): Bitmap = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)

    private fun TestScope.playing(media: Media, answersIn: Duration = 10.milliseconds): Simulation {
        val simulation =
            Simulation(this, wire = { Server(it, answersIn) }) {
                SimulatedItem(metadata = Metadata(artwork = inFile.takeIf { _ -> media.id == it.id }))
            }
        simulation.player.play(media)
        return simulation
    }
}
