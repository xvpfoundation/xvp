package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds

/** The first ones are the tests of `crates/xvp-core/src/captions/layout.rs`, so that both agree. */
class CueLayoutTest {

    @Test
    fun aFreePlaceIsKeptAndTheNextBoxGoesAwayFromTheEdge() {
        val picture = CueBox(0f, 0f, 100f, 100f)
        val first = boxAt(5f, 80f)
        val clear = boxAt(50f, 80f)
        assertEquals(clear, clear.placed(picture, CueDirection.Horizontal, listOf(first)))
        val next = boxAt(6f, 79f).placed(picture, CueDirection.Horizontal, listOf(first))
        assertEquals(boxAt(6f, 60f), next)
        assertEquals(boxAt(9f, 40f), boxAt(9f, 81f).placed(picture, CueDirection.Horizontal, listOf(first, next)))
    }

    @Test
    fun linesThatTouchDoNotSwapBecauseOfAFractionOfAPixel() {
        val picture = CueBox(0f, 0f, 100f, 100f)
        val last = boxAt(5f, 80f)
        assertEquals(last, last.placed(picture, CueDirection.Horizontal, listOf(boxAt(5f, 60.001f))))
        assertNotEquals(last, last.placed(picture, CueDirection.Horizontal, listOf(boxAt(5f, 60.25f))))
    }

    @Test
    fun columnsGoToTheirSideAndLinesSlideIfTheyMust() {
        val picture = CueBox(0f, 0f, 140f, 100f)
        val first = boxAt(50f, 20f)
        assertEquals(boxAt(10f, 20f), first.placed(picture, CueDirection.VerticalLeft, listOf(first)))
        assertEquals(boxAt(90f, 20f), first.placed(picture, CueDirection.VerticalRight, listOf(first)))
        val low = CueBox(0f, 0f, 140f, 40f)
        assertEquals(boxAt(90f, 20f), first.placed(low, CueDirection.Horizontal, listOf(first, boxAt(50f, 0f))))
    }

    @Test
    fun withoutRoomTheTextStaysInsideAndCoversLittle() {
        val first = boxAt(0f, 0f)
        val next = first.placed(CueBox(0f, 0f, 40f, 35f), CueDirection.Horizontal, listOf(first))
        assertEquals(boxAt(0f, 15f), next)
        assertEquals(first, next.placed(CueBox(0f, 0f, 30f, 10f), CueDirection.Horizontal, emptyList()))
    }

    @Test
    fun thePictureCanBeAnywhereInTheView() {
        val picture = CueBox(30f, 200f, 100f, 100f)
        assertEquals(boxAt(30f, 280f), boxAt(0f, 500f).placed(picture, CueDirection.Horizontal, emptyList()))
        assertEquals(boxAt(90f, 200f), boxAt(500f, 0f).placed(picture, CueDirection.Horizontal, emptyList()))
    }

    @Test
    fun textMakesRoomForTheBarOrGoesAboveTheButtons() {
        val view = CueBox(0f, 0f, 400f, 230f)
        val text = CueBox(100f, 180f, 200f, 40f)
        val bar = CueBox(0f, 150f, 400f, 80f)
        assertEquals(110f, text.placed(view, CueDirection.Horizontal, listOf(bar)).top)
        val buttons = CueBox(80f, 85f, 240f, 60f)
        assertEquals(45f, text.placed(view, CueDirection.Horizontal, listOf(bar, buttons)).top)
    }

    @Test
    fun usualSubtitlesStandAtTheBottomInTheMiddle() {
        val group = CueGroup.of(listOf(cue("one"), cue("two"))).single()
        val picture = CueBox(0f, 50f, 1000f, 500f)
        assertEquals(CueBox(400f, 410f, 200f, 100f), group.box(200f, 100f, 50f, picture, picture))
    }

    @Test
    fun usualSubtitlesStayOnTheScreenWhenThePictureIsCutOff() {
        val group = CueGroup.of(listOf(cue("one"))).single()
        val picture = CueBox(-500f, 0f, 2000f, 1000f)
        val visible = CueBox(0f, 0f, 1000f, 1000f)
        assertEquals(CueBox(400f, 820f, 200f, 100f), group.box(200f, 100f, 50f, picture, visible))
    }

    @Test
    fun aPlaceIsAPointOfTheWholePictureAndOneOfTheBox() {
        val picture = CueBox(0f, 100f, 1000f, 500f)
        val group = groupAt(CuePlacement(x = 0.25f, y = 0.5f, anchorX = 0f, anchorY = 0.5f))
        assertEquals(CueBox(250f, 325f, 200f, 50f), group.box(200f, 50f, 50f, picture, picture))
    }

    @Test
    fun aLineIsCountedFromTheTopOrFromTheBottom() {
        val picture = CueBox(0f, 0f, 1000f, 500f)
        fun topOf(line: Int, height: Float) =
            groupAt(CuePlacement(y = if (line < 0) 1f else 0f, anchorY = if (line < 0) 1f else 0f, line = line))
                .box(200f, height, 25f, picture, picture)
                .top
        assertEquals(0f, topOf(0, height = 25f))
        assertEquals(50f, topOf(2, height = 25f))
        assertEquals(475f, topOf(-1, height = 25f))
        assertEquals(425f, topOf(-2, height = 50f))
    }

    @Test
    fun columnsAreCountedFromTheirSide() {
        val picture = CueBox(0f, 0f, 1000f, 500f)
        fun leftOf(x: Float, line: Int, direction: CueDirection) =
            groupAt(CuePlacement(x = x, y = 0f, anchorX = x, anchorY = 0f, line = line, direction = direction))
                .box(30f, 200f, 30f, picture, picture)
                .left
        assertEquals(970f, leftOf(1f, 0, CueDirection.VerticalLeft))
        assertEquals(940f, leftOf(1f, 1, CueDirection.VerticalLeft))
        assertEquals(30f, leftOf(0f, 1, CueDirection.VerticalRight))
    }

    @Test
    fun cuesOfOneRegionShareABox() {
        val region = EngineCue.Region(index = 0, lines = 3, scrollsUp = true)
        fun placement(alignment: Float, region: EngineCue.Region?) =
            CuePlacement(0f, 1f, 0f, 1f, null, 1f, alignment, CueDirection.Horizontal, region)
        val together = listOf(cue("one", placement(0f, region)), cue("two", placement(0.5f, region)))
        assertEquals(listOf(2), CueGroup.of(together).map { it.cues.size })
        val apart = listOf(cue("one", placement(0f, region)), cue("two", placement(0f, region.copy(index = 1))))
        assertEquals(listOf(1, 1), CueGroup.of(apart).map { it.cues.size })
    }

    @Test
    fun usualSubtitlesComeFirstAndTheSecondLanguageAfterThem() {
        val cues =
            listOf(
                cue("sign", CuePlacement(y = 0f)),
                Cue("second", 0.seconds, 1.seconds, isSecond = true),
                cue("first"),
                cue(" "),
                cue(""),
            )
        assertEquals(listOf("first", "second", "sign"), CueGroup.of(cues).map { it.cues.single().text })
    }

    /** What Rust says about a cue at the left edge, with lines that begin at their start. */
    private fun startAtTheLeft(
        isPhysical: Boolean = false,
        hasLogicalAnchor: Boolean = true,
        direction: EngineCue.Direction = EngineCue.Direction.Horizontal,
    ) = EngineCue.Place(0.1, 0.2, 0.0, 0.25, 3, 0.4, 0.0, isPhysical, hasLogicalAnchor, direction, region = null)

    @Test
    fun theStartOfALineIsOnTheRightInArabicAndHebrew() {
        val left = CuePlacement(0.1f, 0.2f, anchorX = 0f, anchorY = 0.25f, line = 3, size = 0.4f, alignment = 0f)
        for (text in listOf("Where?", "12:30", "", "- \uD83D\uDE00 Hello \u0645\u0631\u062D\u0628\u0627")) {
            assertEquals(left, startAtTheLeft().toPlacement(text), text)
        }
        val right = CuePlacement(0.1f, 0.2f, anchorX = 1f, anchorY = 0.25f, line = 3, size = 0.4f, alignment = 1f)
        for (text in listOf("\u0623\u064A\u0646\u061F", "- \uD83D\uDE00 \u05D0\u05D9\u05E4\u05D4 Paul?")) {
            assertEquals(right, startAtTheLeft().toPlacement(text), text)
        }
    }

    @Test
    fun whatSaysLeftMeansLeft() {
        val arabic = "\u0623\u064A\u0646\u061F"
        val physical = startAtTheLeft(isPhysical = true, hasLogicalAnchor = false).toPlacement(arabic)
        assertEquals(0f to 0f, physical.anchorX to physical.alignment)
        val anchored = startAtTheLeft(hasLogicalAnchor = false).toPlacement(arabic)
        assertEquals(0f to 1f, anchored.anchorX to anchored.alignment)
    }

    @Test
    fun columnsBeginAtTheTopOrInRightToLeftTextAtTheBottom() {
        val column = startAtTheLeft(direction = EngineCue.Direction.Left)
        val japanese = column.toPlacement("\u3069\u3053\uFF1F")
        assertEquals(CueDirection.VerticalLeft, japanese.direction)
        assertEquals(0f to 0.25f, japanese.anchorX to japanese.anchorY)
        val arabic = column.toPlacement("\u0623\u064A\u0646\u061F")
        assertEquals(0f to 0.75f, arabic.anchorX to arabic.anchorY)
    }

    @Test
    fun boxesOfAnySizeStayInside() {
        val picture = CueBox(10f, 20f, 300f, 200f)
        for (direction in CueDirection.entries) {
            val occupied = mutableListOf<CueBox>()
            repeat(12) { index ->
                val wish = CueBox(index * 37f % 350, index * 53f % 250, 40f + index * 20, 20f + index)
                val box = wish.placed(picture, direction, occupied)
                assertTrue(box.left >= picture.left && box.right <= picture.right, "$box in $picture")
                assertTrue(box.top >= picture.top && box.bottom <= picture.bottom, "$box in $picture")
                occupied += box
            }
        }
    }

    private fun boxAt(left: Float, top: Float) = CueBox(left, top, 40f, 20f)

    private fun cue(text: String, placement: CuePlacement? = null) =
        Cue(text, 0.seconds, 1.seconds, placement = placement)

    private fun groupAt(placement: CuePlacement) = CueGroup.of(listOf(cue("text", placement))).single()
}
