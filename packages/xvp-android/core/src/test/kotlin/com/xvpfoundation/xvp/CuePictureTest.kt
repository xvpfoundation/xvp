package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.RectF
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.time.Duration.Companion.seconds
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.GraphicsMode

/** Subtitles that are pictures, on their way from Rust to an app. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class CuePictureTest {
    private val interpreter = Interpreter()

    @Test
    fun aPictureStaysTheSameForAsLongAsItIsThere() {
        val first = interpreter.cues(news(picture(1, isNew = true)))
        val one = assertNotNull(first.single().picture)
        assertEquals(listOf(4, 2), one.bitmap.run { listOf(width, height) })
        assertEquals(Color.argb(128, 0, 255, 0), one.bitmap.getPixel(3, 1))

        val second = interpreter.cues(news(picture(1, isNew = false), picture(2, isNew = true)), first)
        assertSame(one, second[0].picture)
        assertEquals(first[0], second[0])
        assertNotEquals(first[0], second[1])

        // What is gone does not come back by its number.
        val last = interpreter.cues(news(picture(1, isNew = false)), interpreter.cues(news(), second))
        assertNull(last.single().picture)
        assertNull(last.single().image)
    }

    @Test
    fun anAppGetsAnImageThatCoversTheWholeVideo() {
        val cue = interpreter.cues(news(picture(1, isNew = true))).single()
        val image = assertNotNull(cue.image)
        assertSame(image, cue.image)
        assertEquals(listOf(8, 20), listOf(image.width, image.height))
        assertEquals(Color.argb(128, 0, 255, 0), image.getPixel(2, 16))
        val seen = (0 until 8 * 20).filter { image.getPixel(it % 8, it / 8) != 0 }
        assertEquals((16..17).flatMap { line -> (2..5).map { line * 8 + it } }, seen)
        // To write it down makes no image.
        assertEquals("image=4x2", cue.toString().substringAfter("placement=null, ").substringBefore(','))
    }

    @Test
    @OptIn(InternalXvpApi::class)
    fun mediaThreeGetsOnlyWhatThereIsToSeeAndItsPlace() {
        val cue = interpreter.cues(news(picture(1, isNew = true))).single()
        val (bitmap, place) = assertNotNull(cue.visibleImage)
        assertSame(cue.picture?.bitmap, bitmap)
        assertEquals(RectF(0.25f, 0.8f, 0.75f, 0.9f), place)
        // What an app has drawn itself has no other place than the whole video.
        assertNull(Cue("", 1.seconds, 2.seconds, image = bitmap).visibleImage)
    }

    @Test
    fun anImageHasALimitWhateverTheFileSays() {
        val tiny = EngineCue.Picture(1, 0.5, 0.5, 1e-9, 1e-9, pixels)
        val cue = interpreter.cues(news(tiny)).single()
        assertEquals(4096, assertNotNull(cue.image).run { maxOf(width, height) })
    }

    @Test
    fun aPlaceIsAPartOfTheVideo() {
        val picture = assertNotNull(picture(1, isNew = true).toPicture())
        assertEquals(RectF(125f, 280f, 175f, 290f), picture.on(RectF(100f, 200f, 200f, 300f)))
    }

    /** Green, and one can look through a half of it. */
    private val pixels = News.Preview.Pixels(4, 2, ByteArray(4 * 8) { if (it % 2 == 1) -128 else 0 })

    private fun picture(number: Int, isNew: Boolean) =
        EngineCue.Picture(number, left = 0.25, top = 0.8, width = 0.5, height = 0.1, pixels.takeIf { isNew })

    private fun news(vararg pictures: EngineCue.Picture) =
        News.Cues(
            1,
            pictures.map { EngineCue(1.seconds, 2.seconds, "", emptyList(), null, isSecond = false, picture = it) },
        )
}
