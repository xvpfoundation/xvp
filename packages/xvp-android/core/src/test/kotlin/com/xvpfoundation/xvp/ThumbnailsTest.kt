package com.xvpfoundation.xvp

import android.graphics.Bitmap
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@OptIn(InternalXvpApi::class)
@RunWith(RobolectricTestRunner::class)
class ThumbnailsTest {

    /** Keeps the questions, and the test answers them. A picture is as wide as the number of its question. */
    private class Painter(engine: PlayerEngine) : Wire(engine) {
        val questions: List<Command.Preview>
            get() = commands<Command.Preview>().filter { it.position != null }

        val isDone: Boolean
            get() = commands<Command.Preview>().last().position == null

        override fun send(command: Command) {
            if (command is Command.Preview) said += Send(command) else super.send(command)
        }

        override suspend fun bitmap(picture: News.Preview.Picture): Bitmap? =
            (picture as News.Preview.Pixels).run { Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888) }
    }

    @Test
    fun aQuestionGetsItsPicture() = runTest {
        val simulation = playing()
        val picture = async { simulation.player.thumbnail(5.minutes) }
        simulation.settle()
        assertEquals(5.minutes, simulation.painter.questions.single().position)
        assertFalse(picture.isCompleted)
        simulation.answer(1)
        assertEquals(1, picture.await()?.width)
        assertEquals(Playing, simulation.state.status)
    }

    @Test
    fun thereMayBeNone() = runTest {
        val simulation = playing()
        val picture = async { simulation.player.thumbnail(5.minutes) }
        simulation.settle()
        simulation.player.core.onNews(News.Preview(1, 1, null))
        assertNull(picture.await())
    }

    @Test
    fun aPlaceOutOfRangeIsTheNearestOne() = runTest {
        val simulation = playing()
        for (position in listOf(-1.minutes, 5.hours)) {
            val _ = async { simulation.player.thumbnail(position) }
            simulation.settle()
        }
        assertEquals(listOf(0.seconds, 10.minutes), simulation.painter.questions.map { it.position })
        simulation.player.close()
    }

    /** A finger moves on, and nobody needs the picture of the place before. */
    @Test
    fun aNewQuestionTakesThePlaceOfTheOneBefore() = runTest {
        val simulation = playing()
        val first = async { simulation.player.thumbnail(1.minutes) }
        simulation.settle()
        val second = async { simulation.player.thumbnail(2.minutes) }
        simulation.settle()
        assertTrue(first.isCompleted)
        assertNull(first.await())
        simulation.answer(1) // too late
        simulation.settle()
        assertFalse(second.isCompleted)
        simulation.answer(2)
        assertEquals(2, second.await()?.width)
    }

    @Test
    fun whoeverStopsWaitingDisturbsNobody() = runTest {
        val simulation = playing()
        val first = async { simulation.player.thumbnail(1.minutes) }
        simulation.settle()
        first.cancel()
        simulation.answer(1)
        val second = async { simulation.player.thumbnail(1.minutes) }
        simulation.settle()
        simulation.answer(2)
        assertNotNull(second.await())
    }

    /** The decoder for small pictures stays while a finger moves, and goes soon after that. */
    @Test
    fun theDecoderGoesWhenNobodyAsksAnyMore() = runTest {
        val simulation = playing()
        for (number in 1..3) {
            val picture = async { simulation.player.thumbnail(number.minutes) }
            simulation.settle()
            simulation.answer(number)
            assertNotNull(picture.await())
            simulation.pass(2.seconds)
            assertFalse(simulation.painter.isDone)
        }
        simulation.pass(1.seconds)
        assertTrue(simulation.painter.isDone)
        // And then nobody says it again.
        val said = simulation.painter.commands<Command.Preview>().size
        simulation.pass(1.minutes)
        assertEquals(said, simulation.painter.commands<Command.Preview>().size)
    }

    @Test
    fun aPictureMayTakeLong() = runTest {
        val simulation = playing()
        val picture = async { simulation.player.thumbnail(5.minutes) }
        simulation.pass(20.seconds) // a busy device, or a slow network
        assertFalse(simulation.painter.isDone)
        simulation.answer(1)
        assertNotNull(picture.await())
        simulation.pass(4.seconds)
        assertTrue(simulation.painter.isDone)
    }

    @Test
    fun theDecoderAlsoGoesWhenNobodyWaitsForThePicture() = runTest {
        val simulation = playing()
        val picture = async { simulation.player.thumbnail(5.minutes) }
        simulation.pass(20.seconds)
        picture.cancel()
        simulation.pass(2.seconds)
        assertFalse(simulation.painter.isDone)
        simulation.pass(2.seconds)
        assertTrue(simulation.painter.isDone)
    }

    @Test
    fun nobodyGetsThePictureOfAnotherItem() = runTest {
        val leave = listOf<XvpPlayer.() -> Unit>({ next() }, { stop() }, { close() }, { play(Media("c")) })
        for (go in leave) {
            val simulation = playing()
            val picture = async { simulation.player.thumbnail(1.minutes) }
            simulation.settle()
            simulation.player.go()
            simulation.settle()
            assertTrue(picture.isCompleted)
            simulation.answer(1)
            assertNull(picture.await())
        }
    }

    /** What still runs when a player closes keeps its scope for a moment. Whoever waited for a picture comes then. */
    @Test
    fun afterTheEndNobodyAsksTheEngine() = runTest {
        val painter = playing().painter
        val thumbnails = Thumbnails(painter, backgroundScope, Any())
        val question = thumbnails.ask(1, 1.minutes)
        thumbnails.close()
        assertNull(question.answer.await())
        thumbnails.rest(question)
        delay(10.seconds)
        assertFalse(painter.isDone)
    }

    @Test
    fun withoutAnItemThereIsNoPicture() = runTest {
        assertNull(Simulation(this).player.thumbnail(1.minutes))
        val simulation = playing()
        simulation.engine.fail(XvpException.Damaged("no end"))
        simulation.settle()
        assertNull(simulation.player.thumbnail(1.minutes))
        assertEquals(emptyList(), simulation.painter.commands<Command.Preview>())
    }

    private val Simulation.painter: Painter
        get() = wire as Painter

    private fun Simulation.answer(number: Int) {
        val pixels = News.Preview.Pixels(number, 1, ByteArray(4 * number))
        player.core.onNews(News.Preview(painter.said.filterIsInstance<Wire.Open>().last().opening.item, number, pixels))
    }

    private fun TestScope.playing(): Simulation {
        val simulation = Simulation(this, wire = ::Painter)
        simulation.player.play(listOf(Media("a"), Media("b")))
        simulation.pass(100.milliseconds)
        return simulation
    }

    private companion object {
        val Playing = PlaybackStatus.Playing
    }
}
