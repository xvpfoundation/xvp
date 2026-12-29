package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
import android.graphics.RectF
import kotlin.math.abs
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.GraphicsMode

/** The view is 640 to 360 pixels, one for each dp. So a line is 20 high, and 29 stay free below. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@OptIn(InternalXvpApi::class)
class SubtitlePainterTest {
    private val painter = SubtitlePainter()
    private val view = RectF(0f, 0f, 640f, 360f)

    /** With margins they leave 5 pixels to a text. */
    private val bar = RectF(0f, 280f, 640f, 360f)

    @Test
    fun usualTextIsInTheMiddleAndLeavesRoomBelow() {
        layOut(cue("Where are you?"))
        val box = assertNotNull(drawn())
        assertEquals(20f, box.height().toFloat(), absoluteTolerance = 1f)
        assertEquals(320f, box.exactCenterX(), absoluteTolerance = 1f)
        assertEquals(360 * 0.92f, box.bottom.toFloat(), absoluteTolerance = 1f)
    }

    @Test
    fun cuesWithoutAPlaceAreBelowEachOtherInOneBox() {
        layOut(cue("- Where are you?"), cue("- Here."))
        val box = assertNotNull(drawn())
        assertEquals(40f, box.height().toFloat(), absoluteTolerance = 1f)
    }

    @Test
    fun colorsOfSpeakersRespectTheViewersOwnChoice() {
        val color = CueStyle(0, 3, color = Color.RED)
        for (direction in CueDirection.entries) {
            val place = CuePlacement(direction = direction)
            val line = Cue("WWW", 0.seconds, 1.seconds, listOf(color), place)
            layOut(line)
            assertTrue(Color.RED in pixels())
            layOut(line, style = SubtitleStyle(textColor = Color.YELLOW))
            assertTrue(Color.YELLOW in pixels())
            assertFalse(Color.RED in pixels())
        }
    }

    @Test
    fun textGrowsWithTheStyleOfTheViewer() {
        layOut(cue("Here."), style = SubtitleStyle(scale = 2f))
        assertEquals(40f, assertNotNull(drawn()).height().toFloat(), absoluteTolerance = 1f)
    }

    @Test
    fun aSmallPlayerHasLargerLettersThanItsHeightSays() {
        layOut(cue("Here."), picture = RectF(0f, 0f, 320f, 180f))
        assertEquals(17f, assertNotNull(drawn()).height().toFloat(), absoluteTolerance = 1f)
    }

    @Test
    fun textMovesAboveControlsAndBack() {
        assertFalse(layOut(cue("Where are you?")))
        val home = assertNotNull(drawn())

        assertTrue(layOut(cue("Where are you?"), controls = listOf(bar)))
        assertEquals(home, drawn(moved = 0f), "it begins where it was")
        val above = assertNotNull(drawn(moved = 1f))
        assertEquals(275f, above.bottom.toFloat(), absoluteTolerance = 1f)
        val between = assertNotNull(drawn(moved = 0.5f))
        assertEquals((home.top + above.top) / 2f, between.top.toFloat(), absoluteTolerance = 1f)

        assertTrue(layOut(cue("Where are you?")))
        assertEquals(between, drawn(moved = 0f), "it turns around where it is")
        assertEquals(home, drawn(moved = 1f))
    }

    @Test
    fun textStaysIfTheControlsAreElsewhere() {
        layOut(cue("Where are you?"))
        val home = drawn()
        assertFalse(layOut(cue("Where are you?"), controls = listOf(RectF(0f, 0f, 640f, 80f))))
        assertEquals(home, drawn())
    }

    @Test
    fun newTextDoesNotMove() {
        layOut(cue("Where are you?"))
        assertFalse(layOut(cue("Here."), controls = listOf(bar)))
        assertEquals(275f, assertNotNull(drawn(moved = 0f)).bottom.toFloat(), absoluteTolerance = 1f)
    }

    @Test
    fun textWaitsIfTheControlsLeaveNoRoom() {
        val rest = listOf(RectF(0f, 0f, 640f, 120f), RectF(0f, 140f, 640f, 360f)) // 20 pixels, but not with a margin
        layOut(cue("Where are you?"))
        val home = drawn()

        assertTrue(layOut(cue("Where are you?"), controls = rest))
        assertEquals(home, drawn(moved = 0.5f), "it goes where it is")
        val half = strongest()
        assertTrue(half in 1..<Color.alpha(SubtitleStyle().backgroundColor), "one still sees a little: $half")
        assertNull(drawn(moved = 1f))
        assertFalse(layOut(cue("Here."), controls = rest), "new text waits as well")
        assertNull(drawn(moved = 0f))

        assertTrue(layOut(cue("Here.")))
        assertNull(drawn(moved = 0f))
        assertEquals(360 * 0.92f, assertNotNull(drawn(moved = 1f)).bottom.toFloat(), absoluteTolerance = 1f)
    }

    @Test
    fun textThatJustFitsBetweenControlsIsThere() {
        // 20.5 pixels between the margins, so that the box does not lie on whole pixels.
        layOut(cue("Here."), controls = listOf(RectF(0f, 0f, 640f, 100.3f), RectF(0f, 130.8f, 640f, 360f)))
        assertNotNull(drawn())
    }

    @Test
    fun theSecondLanguageIsSmallerAndDoesNotJump() {
        val second = Cue("Where are you?", 0.seconds, 1.seconds, isSecond = true)
        layOut(second)
        val alone = assertNotNull(drawn())
        assertEquals(17f, alone.height().toFloat(), absoluteTolerance = 1f)
        assertTrue(alone.bottom < 360 * 0.92f - 19, "there is a line below it")
        layOut(cue("Wo bist du?"), second)
        assertEquals(alone.top, assertNotNull(drawn()).top)
    }

    @Test
    fun aPlaceCountsAgainstThePicture() {
        // The picture has bars on both sides.
        val picture = RectF(100f, 0f, 540f, 360f)
        layOut(cue("Here.", CuePlacement(x = 0f, y = 0f, anchorX = 0f, anchorY = 0f)), picture = picture)
        val box = assertNotNull(drawn())
        assertEquals(100f, box.left.toFloat(), absoluteTolerance = 1f)
        assertEquals(0, box.top)
    }

    @Test
    fun textStaysInsideOfWhatOneSees() {
        // The picture is larger than the view, and only its middle can be seen.
        val picture = RectF(-200f, 0f, 840f, 360f)
        layOut(cue("Here.", CuePlacement(x = 0f, y = 0.5f, anchorX = 0f)), picture = picture)
        assertEquals(0, assertNotNull(drawn()).left)
    }

    @Test
    fun alignmentGoesFromLeftToRightInEveryLanguage() {
        for (text in listOf("Here.", "هنا.")) {
            for ((alignment, isLeft) in listOf(0f to true, 1f to false)) {
                layOut(cue(text, CuePlacement(size = 0.9f, alignment = alignment)))
                val middle = assertNotNull(drawn()).exactCenterX()
                assertEquals(isLeft, middle < 320, "$text at $alignment has its middle at $middle")
            }
        }
    }

    @Test
    fun aRegionFillsFromBelow() {
        fun at(vararg cues: Cue): Rect? {
            layOut(*cues)
            return drawn()
        }
        val one = assertNotNull(at(regionCue("One")))
        val three = assertNotNull(at(regionCue("One"), regionCue("Two"), regionCue("Three")))
        assertEquals(one.bottom, three.bottom)
        assertEquals(60f, three.height().toFloat(), absoluteTolerance = 1f)
        val four = assertNotNull(at(regionCue("One"), regionCue("Two"), regionCue("Three"), regionCue("Four")))
        assertEquals(three.height(), four.height(), "it has only three lines")
        assertEquals(three.bottom, four.bottom)
    }

    @Test
    fun aFullRegionShowsTheNewestLineOnlyIfItScrolls() {
        val lines = listOf("One", "Two", "Three", "Four")
        layOut(*lines.map { regionCue(it) }.toTypedArray())
        val scrolled = pixels()
        layOut(*lines.takeLast(3).map { regionCue(it) }.toTypedArray())
        assertTrue(scrolled.contentEquals(pixels()), "the first line has gone")

        layOut(*lines.map { regionCue(it, scrollsUp = false) }.toTypedArray())
        val cut = pixels()
        layOut(*lines.take(3).map { regionCue(it, scrollsUp = false) }.toTypedArray())
        assertTrue(cut.contentEquals(pixels()), "there is no room for the last line")
    }

    @Test
    fun columnsRunFromTheRightAndAreHigherThanWide() {
        val right = CuePlacement(1f, 0f, 1f, 0f, alignment = 0f, direction = CueDirection.VerticalLeft)
        layOut(cue("彼女は待っています。", right))
        val one = assertNotNull(drawn())
        assertEquals(640, one.right)
        assertEquals(20f, one.width().toFloat(), absoluteTolerance = 1f)
        assertTrue(one.height() > 150)
        layOut(cue("彼女は待っています。\nはい。", right))
        assertEquals(40f, assertNotNull(drawn()).width().toFloat(), absoluteTolerance = 1f)
    }

    @Test
    fun aLongColumnGoesOnInTheNextOne() {
        layOut(cue("彼女は待っています。".repeat(4), CuePlacement(direction = CueDirection.VerticalLeft)))
        val box = assertNotNull(drawn())
        assertTrue(box.width() > 30, "it needs ${box.width()} pixels")
        assertTrue(box.height() <= 360 * 0.9f + 1)
    }

    @Test
    fun lettersFollowTheLanguageOfTheTrack() {
        fun pixels(language: String): IntArray {
            val track = Track.Subtitles("s", language = language)
            layOut(cue("直 骨 与"), tracks = Tracks(subtitles = listOf(track), currentSubtitles = track))
            return pixels()
        }
        assertFalse(pixels("ja").contentEquals(pixels("zh-Hans")), "these letters are written in two ways")
    }

    @Test
    fun stylesOfPartsAreDrawn() {
        val direction = CueDirection.entries
        for (it in direction) {
            fun pixels(style: CueStyle?): IntArray {
                val placement = CuePlacement(direction = it)
                layOut(Cue("Here 彼女", 0.seconds, 1.seconds, listOfNotNull(style), placement))
                return pixels()
            }
            val plain = pixels(null)
            val all =
                listOf(
                    CueStyle(0, 7, isBold = true),
                    CueStyle(0, 7, isItalic = true),
                    CueStyle(0, 7, isUnderlined = true),
                    CueStyle(0, 7, isStruckThrough = true),
                )
            for (style in all) assertFalse(plain.contentEquals(pixels(style)), "$it: $style")
        }
    }

    @Test
    fun karaokeFillsFromTheLeftAndKeepsTheOutlineOffUntilSung() {
        val outline = EngineCue.Edge(0.01f, Color.GREEN)
        val shadow = EngineCue.Edge(0.025f, Color.BLUE)
        val style = EngineCue.Appearance(0.18f, outline, shadow)
        fun frame(progress: Float, edge: Boolean = true): IntArray {
            val syllable = EngineCue.Syllable(0, 4, progress, Color.RED, edge)
            layOut(line(style.copy(karaoke = listOf(syllable))))
            return pixels()
        }
        val before = frame(0f, edge = false)
        assertTrue(Color.RED in before)
        assertFalse(Color.GREEN in before)
        val halfway = frame(0.5f)
        assertTrue(Color.GREEN in halfway)
        assertTrue(Color.BLUE in halfway)
        val red = halfway.indices.filter { halfway[it] == Color.RED }
        val white = halfway.indices.filter { halfway[it] == Color.WHITE }
        assertTrue(red.isNotEmpty() && white.isNotEmpty())
        assertTrue(white.maxOf { it % 640 } < red.minOf { it % 640 })
        val after = frame(1f)
        assertFalse(Color.RED in after)
        assertTrue(Color.WHITE in after)
    }

    @Test
    fun karaokeContinuesOntoTheNextLineWithoutFillingBothAtOnce() {
        val text = "WWWW\nWWWW"
        val syllable = EngineCue.Syllable(0, text.length, 0.5f, Color.RED, true)
        val style = EngineCue.Appearance(0.13f, null, null, karaoke = listOf(syllable))
        val color = EngineCue.Style(0, text.length, 0, Color.WHITE)
        val cue = EngineCue(0.seconds, 3.seconds, text, listOf(color), null, false, appearance = style)
        layOut(Interpreter().cues(News.Cues(1, listOf(cue))).single())
        val pixels = pixels()
        val red = pixels.indices.filter { pixels[it] == Color.RED }
        val white = pixels.indices.filter { pixels[it] == Color.WHITE }
        assertTrue(red.isNotEmpty() && white.isNotEmpty())
        assertTrue(white.last() < red.first())
    }

    @Test
    fun aFilmCanFadeScaleAndTurnItsLetters() {
        val style = EngineCue.Appearance(0.12f, null, null)
        layOut(line(style))
        val usual = assertNotNull(drawn())
        layOut(line(style.copy(scaleX = 1.5f, scaleY = 0.75f)))
        val stretched = assertNotNull(drawn())
        assertTrue(stretched.width() > usual.width() && stretched.height() < usual.height())
        layOut(line(style.copy(rotation = 90f)))
        val turned = assertNotNull(drawn())
        assertTrue(turned.height() > turned.width())
        layOut(line(style.copy(opacity = 0.5f)))
        assertNotNull(drawn())
        assertTrue(pixels().maxOf { Color.alpha(it) } in 126..129)
        layOut(line(style.copy(opacity = 0f)))
        assertNull(drawn())
        layOut(line(style.copy(opacity = 0f)), style = SubtitleStyle(textColor = Color.YELLOW))
        assertTrue(Color.YELLOW in pixels())
    }

    private fun line(style: EngineCue.Appearance): Cue {
        val color = EngineCue.Style(0, 4, 0, Color.WHITE)
        val cue = EngineCue(0.seconds, 3.seconds, "WWWW", listOf(color), null, false, appearance = style)
        return Interpreter().cues(News.Cues(1, listOf(cue))).single()
    }

    @Test
    fun imagesCoverThePicture() {
        val image = Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.RED) }
        layOut(Cue("", 0.seconds, 1.seconds, image = image), picture = RectF(100f, 0f, 540f, 360f))
        assertEquals(Rect(100, 0, 540, 360), drawn())
    }

    @Test
    fun aPictureFromTheEngineIsAtItsPlaceOnTheVideo() {
        val sign = sign(left = 0.25, top = 0.8, width = 0.5, height = 0.1)
        layOut(sign)
        assertEquals(Rect(160, 288, 480, 324), drawn())
        // Controls go over it, and nothing moves.
        assertFalse(layOut(sign, controls = listOf(bar)))
        assertEquals(Rect(160, 288, 480, 324), drawn(moved = 0f))
        layOut(sign, picture = RectF(0f, 0f, 320f, 180f))
        assertEquals(Rect(80, 144, 240, 162), drawn())
    }

    @Test
    fun theSecondLanguageMakesRoomForAPictureAndMovesBack() {
        val words = Cue("Where are you?", 0.seconds, 3.seconds, isSecond = true)
        val picture = sign(left = 0.25, top = 0.75, width = 0.5, height = 0.25)
        layOut(words)
        val home = assertNotNull(drawn())
        layOut(picture, words)
        val together = assertNotNull(drawn())
        assertTrue(together.top < 270, "the words are above the sign")
        val pixels = pixels()
        for (y in 270 until 360) {
            assertTrue((160 until 480).all { x -> pixels[640 * y + x] == Color.WHITE }, "nothing covers row $y")
        }
        layOut(words)
        assertEquals(home, drawn())
    }

    @Test
    fun aPictureFromTheEngineStaysInViewIfTheVideoIsCutOff() {
        val sign = sign(left = 0.25, top = 0.85, width = 0.5, height = 0.1)
        layOut(sign, picture = RectF(0f, -40f, 640f, 400f))
        assertEquals(Rect(160, 360 - 44, 480, 360), drawn())
        layOut(sign(left = 0.0, top = 0.0, width = 1.0, height = 1.0), picture = RectF(0f, -40f, 640f, 400f))
        assertEquals(Rect(0, 0, 640, 360), drawn())
    }

    @Test
    fun aSecondDiscSubtitleHasItsOwnPlaceAboveTheFirstInEitherOrder() {
        val first = sign(0.25, 0.8, 0.5, 0.1)
        val second = sign(0.25, 0.8, 0.5, 0.1, isSecond = true)
        layOut(first, second)
        val both = assertNotNull(drawn())
        assertTrue(both.top < 270)
        assertEquals(324, both.bottom)
        val forward = pixels()
        layOut(second, first)
        assertTrue(pixels().contentEquals(forward))
        layOut(second)
        assertEquals(Rect(160, 288, 480, 324), drawn())
        layOut(first, sign(0.25, 0.1, 0.5, 0.1, isSecond = true))
        assertEquals(Rect(160, 36, 480, 324), drawn())
        val atTop = sign(0.25, 0.0, 0.5, 0.1)
        layOut(atTop, sign(0.25, 0.0, 0.5, 0.1, isSecond = true))
        assertEquals(Rect(160, 0, 480, 72), drawn())
        layOut(sign(0.0, 0.0, 1.0, 1.0), sign(0.0, 0.0, 1.0, 1.0, isSecond = true))
        assertEquals(Rect(160, 0, 480, 360), drawn())
    }

    private fun sign(left: Double, top: Double, width: Double, height: Double, isSecond: Boolean = false): Cue {
        val pixels = News.Preview.Pixels(64, 8, ByteArray(4 * 64 * 8) { -1 })
        val picture = EngineCue.Picture(1, left, top, width, height, pixels)
        val cue = EngineCue(0.seconds, 1.seconds, "", emptyList(), null, isSecond = isSecond, picture = picture)
        return Interpreter().cues(News.Cues(1, listOf(cue))).single()
    }

    @Test
    fun nothingIsDrawnWithoutCuesOrRoom() {
        layOut()
        assertNull(drawn())
        layOut(cue("  "))
        assertNull(drawn())
        layOut(cue("Here."), picture = RectF())
        assertNull(drawn())
    }

    @Test
    fun aLargerPictureTakesItsTextAlong() {
        layOut(cue("Here."), picture = RectF(0f, 0f, 320f, 180f))
        assertFalse(layOut(cue("Here.")), "it does not run after the picture")
        assertNotEquals(17, assertNotNull(drawn(moved = 0f)).height())
    }

    @IgnorableReturnValue
    private fun layOut(
        vararg cues: Cue,
        controls: List<RectF> = emptyList(),
        style: SubtitleStyle = SubtitleStyle(),
        tracks: Tracks = Tracks(),
        picture: RectF = view,
    ): Boolean =
        painter.layOut(cues.asList(), tracks, style, picture, view.width(), view.height(), controls, density = 1f)

    private var bitmap = Bitmap.createBitmap(640, 360, Bitmap.Config.ARGB_8888)

    private fun pixels(moved: Float = 1f): IntArray {
        bitmap.eraseColor(Color.TRANSPARENT)
        painter.draw(Canvas(bitmap), moved)
        return IntArray(640 * 360).also { bitmap.getPixels(it, 0, 640, 0, 0, 640, 360) }
    }

    /** What is not empty. Null if nothing is. */
    private fun drawn(moved: Float = 1f): Rect? {
        val pixels = pixels(moved)
        // An edge that lies on half a pixel is hardly there.
        val seen = pixels.indices.filter { Color.alpha(pixels[it]) > 8 }
        if (seen.isEmpty()) return null
        return Rect(seen.minOf { it % 640 }, seen.first() / 640, seen.maxOf { it % 640 } + 1, seen.last() / 640 + 1)
    }

    /** The alpha of the background of what was drawn last. */
    private fun strongest(): Int {
        val all = IntArray(640 * 360).also { bitmap.getPixels(it, 0, 640, 0, 0, 640, 360) }
        return all.maxOf { if (abs(Color.red(it)) < 8) Color.alpha(it) else 0 }
    }

    private fun cue(text: String, placement: CuePlacement? = null) =
        Cue(text, 0.seconds, 1.seconds, placement = placement)

    private fun regionCue(text: String, scrollsUp: Boolean = true) =
        cue(
            text,
            CuePlacement(
                x = 0.5f,
                y = 0.9f,
                anchorX = 0.5f,
                anchorY = 1f,
                line = null,
                size = 0.4f,
                alignment = 0f,
                direction = CueDirection.Horizontal,
                region = EngineCue.Region(0, 3, scrollsUp),
            ),
        )
}
