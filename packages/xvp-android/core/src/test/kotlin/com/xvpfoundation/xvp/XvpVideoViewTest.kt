package com.xvpfoundation.xvp

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.SurfaceTexture
import android.os.Looper
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.TextureView
import android.view.View
import android.view.View.MeasureSpec.AT_MOST
import android.view.View.MeasureSpec.EXACTLY
import android.view.View.MeasureSpec.UNSPECIFIED
import android.view.accessibility.CaptioningManager
import android.widget.FrameLayout
import java.lang.reflect.Proxy
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotSame
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.GraphicsMode

/** One pixel for each dp. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@OptIn(InternalXvpApi::class)
class XvpVideoViewTest {
    private val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
    private val frame = FrameLayout(activity).also(activity::setContentView)
    private val view = XvpVideoView(activity)

    private val pictures: View
        get() = view.getChildAt(0)

    private val front: View
        get() = view.getChildAt(1)

    private fun TestScope.film(size: VideoSize? = VideoSize(640, 480)): Simulation {
        val simulation = Simulation(this) { SimulatedItem(videoSize = size) }
        simulation.player.open(Media("film"))
        simulation.pass(1.seconds)
        return simulation
    }

    private fun show(width: Int = 640, height: Int = 360) {
        frame.addView(view, FrameLayout.LayoutParams(width, height))
        layOut()
    }

    /** What a frame does. */
    private fun layOut() {
        frame.measure(exactly(1000), exactly(1000))
        frame.layout(0, 0, 1000, 1000)
    }

    /** Robolectric makes no surfaces, and takes none away. */
    private val holder =
        Surface(SurfaceTexture(0)).let { surface ->
            val type = SurfaceHolder::class.java
            Proxy.newProxyInstance(type.classLoader, arrayOf(type)) { _, _, _ -> surface } as SurfaceHolder
        }

    private fun makeSurface() {
        for (callback in shadowOf(pictures as SurfaceView).fakeSurfaceHolder.callbacks) {
            callback.surfaceChanged(holder, 0, pictures.width, pictures.height)
        }
    }

    private fun loseSurface() {
        for (callback in shadowOf(pictures as SurfaceView).fakeSurfaceHolder.callbacks) callback.surfaceDestroyed(holder)
    }

    private fun draw(): Bitmap = Bitmap.createBitmap(640, 360, Bitmap.Config.ARGB_8888).also { view.draw(Canvas(it)) }

    private fun Bitmap.pixels() = IntArray(width * height).also { getPixels(it, 0, width, 0, 0, width, height) }

    // Its size

    private fun exactly(size: Int) = View.MeasureSpec.makeMeasureSpec(size, EXACTLY)

    private fun atMost(size: Int) = View.MeasureSpec.makeMeasureSpec(size, AT_MOST)

    private val anything = View.MeasureSpec.makeMeasureSpec(0, UNSPECIFIED)

    private fun assertMeasures(width: Int, height: Int, widthSpec: Int, heightSpec: Int) {
        view.measure(widthSpec, heightSpec)
        assertEquals(width to height, view.measuredWidth to view.measuredHeight)
    }

    @Test
    fun aSideThatIsOpenFollowsFromTheFilm() = runTest {
        assertMeasures(640, 360, exactly(640), anything)
        assertMeasures(640, 360, exactly(640), atMost(1000))
        assertMeasures(640, 360, anything, exactly(360))
        assertMeasures(320, 180, anything, anything)
        view.player = film().player
        show()
        assertMeasures(640, 480, exactly(640), anything)
        assertMeasures(480, 360, anything, exactly(360))
        assertMeasures(400, 300, atMost(500), atMost(300))
        assertMeasures(320, 240, anything, anything)
    }

    @Test
    fun aSideThatIsGivenIsKept() {
        assertMeasures(300, 700, exactly(300), exactly(700))
        assertMeasures(640, 100, exactly(640), atMost(100))
        assertMeasures(0, 0, exactly(0), anything)
    }

    @Test
    fun aMarginInsideBelongsToTheSize() {
        view.setPadding(10, 20, 30, 40)
        assertMeasures(680, 420, exactly(680), anything)
        show(680, 420)
        assertEquals(640 to 360, pictures.width to pictures.height)
        assertEquals(10 to 20, pictures.left to pictures.top)
    }

    @Test
    fun theFilmFitsFillsOrStretches() = runTest {
        view.player = film().player
        show()
        fun place() = pictures.run { listOf(left, top, right, bottom) }
        assertEquals(listOf(80, 0, 560, 360), place())
        view.fit = VideoFit.Crop
        layOut()
        assertEquals(listOf(0, -60, 640, 420), place())
        view.fit = VideoFit.Stretch
        layOut()
        assertEquals(listOf(0, 0, 640, 360), place())
    }

    @Test
    @Suppress("DEPRECATION") // Robolectric wants a layout file instead, and the tests of a library cannot have one.
    fun xmlCanSayIt() {
        fun view(name: Int, value: String) =
            XvpVideoView(activity, Robolectric.buildAttributeSet().addAttribute(name, value).build())
        for (fit in VideoFit.entries) assertEquals(fit, view(R.attr.xvp_fit, fit.name.lowercase()).fit)
        for (type in SurfaceType.entries) {
            assertEquals(type, view(R.attr.xvp_surfaceType, type.name.lowercase()).surfaceType)
        }
    }

    // Its pictures

    @Test
    fun itIsBlackUntilTheFirstPicture() = runTest {
        val simulation = film()
        view.player = simulation.player
        show()
        view.background = null // what is behind it shows where the pictures will be
        assertFalse(view.hasPicture.value)
        assertTrue(draw().pixels().all { it == Color.BLACK })
        makeSurface()
        simulation.pass(1.seconds)
        assertTrue(view.hasPicture.value)
        assertTrue(draw().pixels().all { it == 0 })
    }

    @Test
    fun thereIsNoBlackBetweenTwoFilms() = runTest {
        val simulation =
            Simulation(this) {
                SimulatedItem(20.seconds, if (it.id == "b") 60.seconds else 0.seconds, videoSize = VideoSize(640, 480))
            }
        view.player = simulation.player
        show()
        view.background = null
        makeSurface()
        simulation.player.play(listOf(Media("a"), Media("b")))
        simulation.pass(20.seconds + 100.milliseconds)
        assertEquals("b", simulation.state.media?.id)
        layOut()
        assertEquals(480 to 360, pictures.width to pictures.height)
        assertTrue(draw().pixels().all { it == 0 })
        // It takes too long, and nobody wants to look at the old picture for that time.
        simulation.pass(1.seconds)
        assertTrue(draw().pixels().all { it == Color.BLACK })
    }

    /** Two screens show the same player while one of them goes and the other one comes. */
    @Test
    fun theLastPictureStaysWhenANewerPlaceGetsThem() = runTest {
        val simulation = film()
        view.player = simulation.player
        show()
        makeSurface()
        simulation.pass(1.seconds)
        val next = simulation.player.addOutput()
        val surface = Surface(SurfaceTexture(0))
        next.setSurface(surface, 640, 360)
        simulation.pass(1.seconds)
        assertTrue(next.hasPicture.value)
        assertTrue(view.hasPicture.value)
        simulation.player.play(Media("another film"))
        simulation.pass(1.seconds)
        assertTrue(next.hasPicture.value)
        assertFalse(view.hasPicture.value)
        next.close()
        simulation.pass(1.seconds)
        assertTrue(view.hasPicture.value)
    }

    @Test
    fun aSurfaceThatIsGoneTakesTheLastPictureWithIt() = runTest {
        val simulation = film()
        view.player = simulation.player
        show()
        makeSurface()
        simulation.pass(1.seconds)
        simulation.player.addOutput().setSurface(Surface(SurfaceTexture(0)), 640, 360)
        simulation.pass(1.seconds)
        loseSurface()
        assertFalse(view.hasPicture.value)
        makeSurface()
        simulation.pass(1.seconds)
        assertFalse(view.hasPicture.value) // the new one is empty, and the pictures are elsewhere
    }

    @Test
    fun itHoldsNoPlayerThatNobodySees() = runTest {
        val simulation = film()
        view.player = simulation.player
        show()
        makeSurface()
        simulation.pass(1.seconds)
        assertTrue(view.hasPicture.value)
        frame.removeView(view)
        assertFalse(view.hasPicture.value)
        simulation.player.play()
        simulation.pass(1.seconds)
        assertFalse(front.keepScreenOn) // it does not hear of that
        frame.addView(view)
        makeSurface()
        simulation.pass(1.seconds)
        assertTrue(view.hasPicture.value)
        assertTrue(front.keepScreenOn)
        view.player = null
        assertFalse(view.hasPicture.value)
        assertFalse(front.keepScreenOn)
    }

    @Test
    fun theScreenStaysOnOnlyForPictures() = runTest {
        val song = film(size = null)
        view.player = song.player
        show()
        song.player.play()
        song.pass(1.seconds)
        assertFalse(front.keepScreenOn)
        val film = film()
        view.player = film.player
        film.player.play()
        film.pass(1.seconds)
        assertTrue(front.keepScreenOn)
        film.player.pause()
        film.pass(1.seconds)
        assertFalse(front.keepScreenOn)
    }

    @Test
    fun anotherKindOfSurfaceTakesItsPlace() = runTest {
        val simulation = film()
        view.player = simulation.player
        show()
        makeSurface()
        simulation.pass(1.seconds)
        val before = assertIs<SurfaceView>(pictures)
        loseSurface()
        view.surfaceType = SurfaceType.Texture
        layOut()
        assertIs<TextureView>(pictures)
        assertEquals(480 to 360, pictures.width to pictures.height)
        assertNull(before.parent)
        assertEquals(2, view.childCount)
        assertFalse(view.hasPicture.value)
        view.surfaceType = SurfaceType.Surface
        layOut()
        assertNotSame(before, pictures)
        makeSurface()
        simulation.pass(1.seconds)
        assertTrue(view.hasPicture.value)
    }

    // Its subtitles

    private val green = SubtitleStyle(backgroundColor = Color.GREEN)

    private fun hasWords() = draw().pixels().any { it == Color.GREEN }

    @Test
    fun itDrawsTheSubtitles() = runTest {
        val simulation = film()
        view.player = simulation.player
        view.subtitleStyle = green
        show()
        assertFalse(hasWords())
        simulation.engine.showCues(listOf(Cue("Hello", 0.seconds, 9.minutes), Cue("Paul", 0.seconds, 9.minutes)))
        simulation.settle()
        assertTrue(hasWords())
        assertEquals("Hello\nPaul", front.contentDescription)
        simulation.engine.showCues(emptyList())
        simulation.settle()
        assertFalse(hasWords())
        assertNull(front.contentDescription)
        simulation.engine.showCues(listOf(Cue("Hello", 0.seconds, 9.minutes)))
        simulation.settle()
        view.player = null
        assertFalse(hasWords())
    }

    @Test
    fun theyLookAsTheViewerLikesUntilTheAppSaysMore() {
        val settings = shadowOf(activity.getSystemService(CaptioningManager::class.java))
        settings.setFontScale(1.5f)
        show()
        assertEquals(SubtitleStyle(scale = 1.5f), view.subtitleStyle)
        settings.setFontScale(2f)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(SubtitleStyle(scale = 2f), view.subtitleStyle)
        view.subtitleStyle = green
        settings.setFontScale(1f)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(green, view.subtitleStyle)
    }
}
