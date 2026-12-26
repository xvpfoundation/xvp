package com.xvpfoundation.xvp

import android.graphics.SurfaceTexture
import android.view.Surface
import java.util.concurrent.CountDownLatch
import kotlin.concurrent.thread
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@OptIn(ExperimentalCoroutinesApi::class, InternalXvpApi::class)
@RunWith(RobolectricTestRunner::class)
class VideoOutputTest {

    @Test
    fun theNewestPlaceGetsThePictures() = runTest {
        val simulation = playing()
        val first = simulation.player.addOutput()
        val second = simulation.player.addOutput()
        assertEquals(emptyList(), simulation.shown)
        val (a, b, c) = List(3) { surface() }
        first.setSurface(a, 1920, 1080)
        second.setSurface(b, 640, 360)
        // The one behind it can come and go, and nobody sees it.
        first.clearSurface()
        first.setSurface(c, 1920, 1080)
        assertEquals(listOf(a, b), simulation.shown)
        assertFalse(first.hasPicture.value)
        assertTrue(second.hasPicture.value)
        second.close()
        assertEquals(listOf(a, b, c), simulation.shown)
        assertTrue(first.hasPicture.value)
        assertFalse(second.hasPicture.value)
        first.close()
        assertEquals(listOf(a, b, c, null), simulation.shown)
        assertFalse(first.hasPicture.value)
    }

    /** As in the background, or while a small window opens. */
    @Test
    fun aPlaceWithoutASurfaceKeepsItsRank() = runTest {
        val simulation = playing()
        val first = simulation.player.addOutput()
        val second = simulation.player.addOutput()
        val (a, b) = List(2) { surface() }
        first.setSurface(a, 1920, 1080)
        second.setSurface(b, 640, 360)
        second.clearSurface()
        assertSame(a, simulation.shown.last())
        second.setSurface(b, 640, 360)
        assertSame(b, simulation.shown.last())
    }

    @Test
    fun thePlayerLoadsNoMoreThanFits() = runTest {
        val simulation = playing()
        fun view() = simulation.wire.said.filterIsInstance<Wire.Prefer>().last().view
        assertEquals(null, view())
        val output = simulation.player.addOutput()
        val surface = surface()
        output.setSurface(surface, 640, 360)
        assertEquals(ViewSize(640, 360), view())
        output.setSurface(surface, 1920, 1080)
        assertEquals(ViewSize(1920, 1080), view())
        // It is the same surface, so nothing has to stop drawing.
        assertEquals(listOf<Surface?>(surface), simulation.shown)
        // The viewer is back in a moment, and wants to see what they have seen before.
        val said = simulation.wire.said.filterIsInstance<Wire.Prefer>().size
        output.clearSurface()
        output.setSurface(surface, 0, 0)
        assertEquals(said, simulation.wire.said.filterIsInstance<Wire.Prefer>().size)
    }

    @Test
    fun aPictureIsThereOnceTheItemIsReady() = runTest {
        val simulation = Simulation(this) { SimulatedItem(videoSize = VideoSize(4, 3).takeIf { _ -> it.id != "sound" }) }
        val output = simulation.player.addOutput()
        output.setSurface(surface(), 1920, 1080)
        val seen = ArrayList<Boolean>()
        val _ = backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { output.hasPicture.collect(seen::add) }
        simulation.player.play(listOf(Media("a"), Media("sound"), Media("b")))
        assertFalse(output.hasPicture.value)
        simulation.pass(100.milliseconds)
        assertTrue(output.hasPicture.value)
        // A place must not show the picture of the item before, nor flicker while the same item goes on.
        simulation.player.seekTo(5.minutes)
        simulation.pass(100.milliseconds)
        assertEquals(listOf(false, true), seen)
        simulation.player.next()
        assertFalse(output.hasPicture.value)
        simulation.pass(100.milliseconds)
        assertFalse(output.hasPicture.value)
        simulation.player.next()
        simulation.pass(100.milliseconds)
        assertEquals(listOf(false, true, false, true), seen)
        simulation.player.close()
        assertEquals(listOf(false, true, false, true, false), seen)
    }

    /** Between two films there is no black, but nobody looks at an old picture for long. */
    @Test
    fun theLastPictureStaysWhenAnItemFollowsByItself() = runTest {
        val items =
            mapOf(
                "a" to SimulatedItem(20.seconds, videoSize = VideoSize(4, 3)),
                "b" to SimulatedItem(20.seconds),
                "sound" to SimulatedItem(20.seconds, videoSize = null),
                "c" to SimulatedItem(20.seconds),
                "slow" to SimulatedItem(20.seconds, loadsIn = 60.seconds),
            )
        val simulation = Simulation(this) { items.getValue(it.id) }
        val output = simulation.player.addOutput()
        output.setSurface(surface(), 1920, 1080)
        simulation.player.play(items.keys.map(::Media))
        simulation.pass(1.seconds)
        val seen = ArrayList<Boolean>()
        val _ = backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { output.hasPicture.collect(seen::add) }
        simulation.forgetStates()
        simulation.pass(20.seconds)
        assertEquals("b", simulation.state.media?.id)
        assertEquals(listOf(true), seen)
        assertEquals(listOf(VideoSize(4, 3), VideoSize(1920, 1080)), simulation.states.map { it.videoSize }.distinct())
        // Sound has a cover, and no picture of another item.
        simulation.pass(20.seconds)
        assertEquals("sound", simulation.state.media?.id)
        assertEquals(listOf(true, false), seen)
        assertEquals(null, simulation.state.videoSize)
        simulation.pass(39.seconds + 200.milliseconds)
        assertEquals("slow", simulation.state.media?.id)
        assertEquals(listOf(true, false, true), seen.take(3))
        simulation.pass(1.seconds)
        assertEquals(listOf(true, false, true, false), seen)
        assertEquals(null, simulation.state.videoSize)
    }

    @Test
    fun anotherSurfaceDoesNotHaveTheLastPicture() = runTest {
        val simulation = Simulation(this) { SimulatedItem(20.seconds, if (it.id == "b") 60.seconds else 0.seconds) }
        val output = simulation.player.addOutput()
        output.setSurface(surface(), 1920, 1080)
        simulation.player.play(listOf(Media("a"), Media("b")))
        simulation.pass(20.seconds + 100.milliseconds)
        assertEquals("b", simulation.state.media?.id)
        assertTrue(output.hasPicture.value)
        val other = simulation.player.addOutput()
        other.setSurface(surface(), 640, 360)
        assertFalse(output.hasPicture.value)
        assertFalse(other.hasPicture.value)
    }

    @Test
    fun aPictureIsToBeSeenWhileTheRestLoads() = runTest {
        val simulation = Simulation(this) { SimulatedItem(loadsIn = 5.seconds) }
        val output = simulation.player.addOutput()
        output.setSurface(surface(), 1920, 1080)
        simulation.player.play(Media("a"))
        simulation.pass(1.seconds)
        assertFalse(output.hasPicture.value)
        simulation.player.core.onNews(News.PictureSize(1, 1920, 1080))
        assertTrue(output.hasPicture.value)
        assertEquals(PlaybackStatus.Loading, simulation.state.status)
    }

    @Test
    fun aClosedPlaceDoesNothing() = runTest {
        val simulation = playing()
        val output = simulation.player.addOutput()
        output.close()
        output.setSurface(surface(), 640, 360)
        output.clearSurface()
        output.close()
        assertEquals(emptyList(), simulation.shown)
    }

    /** A view does this when it goes away, and often that is after the player. */
    @Test
    fun aSurfaceIsFreeAlsoIfThePlayerIsClosed() = runTest {
        val simulation = playing()
        val output = simulation.player.addOutput()
        output.setSurface(surface(), 640, 360)
        simulation.player.close()
        output.clearSurface()
        assertEquals(null, simulation.shown.last())
        output.close()
    }

    /** To leave a surface takes up to half a second. */
    @Test
    fun nobodyElseWaitsForASurface() = runTest {
        val isLeaving = CountDownLatch(1)
        val mayLeave = CountDownLatch(1)
        val simulation =
            Simulation(
                this,
                wire = { engine ->
                    object : Wire(engine) {
                        override fun show(surface: Surface?) {
                            super.show(surface)
                            if (surface == null) {
                                isLeaving.countDown()
                                mayLeave.await()
                            }
                        }
                    }
                },
            )
        simulation.player.play(Media("a"))
        simulation.pass(1.seconds)
        val output = simulation.player.addOutput()
        output.setSurface(surface(), 640, 360)
        val main = thread { output.clearSurface() }
        isLeaving.await()
        assertTrue(simulation.player.position() > 800.milliseconds)
        simulation.player.pause()
        simulation.settle()
        assertEquals(PlaybackStatus.Paused(), simulation.state.status)
        mayLeave.countDown()
        main.join()
        assertFalse(output.hasPicture.value)
    }

    private val Simulation.shown: List<Surface?>
        get() = wire.said.filterIsInstance<Wire.Show>().map { it.surface }

    private fun surface() = Surface(SurfaceTexture(0))

    private fun TestScope.playing(): Simulation {
        val simulation = Simulation(this)
        simulation.player.play(Media("a"))
        simulation.pass(1.seconds)
        return simulation
    }
}
