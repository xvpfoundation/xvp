package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.time.Duration.Companion.seconds

/** What Rust says, and what an app sees of it. */
class InterpreterTest {

    private val interpreter = Interpreter()
    private val media = Media("film")

    @Test
    fun aCueKeepsItsTextAndItsPlace() {
        val place =
            EngineCue.Place(
                x = 0.25,
                y = 0.5,
                anchorX = 0.0,
                anchorY = 1.0,
                line = -2,
                size = 0.4,
                align = 0.0,
                isPhysical = true,
                hasLogicalAnchor = false,
                direction = EngineCue.Direction.Left,
                region = null,
            )
        val style = EngineCue.Style(start = 1, end = 3, flags = 5)
        val heard = EngineCue(1.seconds, 2.seconds, "Hallo", listOf(style), place, isSecond = true)
        val cue = interpreter.cues(News.Cues(1, listOf(heard))).single()
        assertEquals("Hallo", cue.text)
        assertEquals(1.seconds, cue.start)
        assertEquals(2.seconds, cue.end)
        assertEquals(true, cue.isSecond)
        assertEquals(listOf(CueStyle(1, 3, isBold = true, isUnderlined = true)), cue.styles)
        val expected = CuePlacement(0.25f, 0.5f, 0f, 1f, line = -2, size = 0.4f, alignment = 0f, CueDirection.VerticalLeft)
        assertEquals(expected, cue.placement)
    }

    @Test
    fun aRegionAndTheStartOfAnArabicLineReachThePainter() {
        val region = EngineCue.Region(1, 3, scrollsUp = true)
        val place =
            EngineCue.Place(
                x = 0.9,
                y = 0.9,
                anchorX = 0.0,
                anchorY = 1.0,
                line = null,
                size = 0.5,
                align = 0.0,
                isPhysical = false,
                hasLogicalAnchor = true,
                direction = EngineCue.Direction.Horizontal,
                region = region,
            )
        val heard = EngineCue(1.seconds, 2.seconds, "مرحبا", emptyList(), place, isSecond = false)
        val cue = interpreter.cues(News.Cues(1, listOf(heard))).single()
        assertEquals(region, cue.placement?.region)
        assertEquals(1f, cue.placement?.anchorX)
        assertEquals(1f, cue.placement?.alignment)
    }

    @Test
    fun aCueWithoutAPlaceHasNone() {
        val heard = EngineCue(1.seconds, 2.seconds, "Hallo", emptyList(), null, isSecond = false)
        assertNull(interpreter.cues(News.Cues(1, listOf(heard))).single().placement)
    }

    @Test
    fun eachLookHasItsBit() {
        val styles = listOf(1, 2, 4, 8, 0, 15).map { EngineCue.Style(0, 1, it) }
        val heard = EngineCue(1.seconds, 2.seconds, "a", styles, null, isSecond = false)
        val expected =
            listOf(
                CueStyle(0, 1, isBold = true),
                CueStyle(0, 1, isItalic = true),
                CueStyle(0, 1, isUnderlined = true),
                CueStyle(0, 1, isStruckThrough = true),
                CueStyle(0, 1),
                CueStyle(0, 1, isBold = true, isItalic = true, isUnderlined = true, isStruckThrough = true),
            )
        assertEquals(expected, interpreter.cues(News.Cues(1, listOf(heard))).single().styles)
    }

    @Test
    fun theFileSaysWhoSings() {
        val metadata = interpreter.metadata(News.About(1, mapOf("title" to "T", "artist" to "A", "album" to "B"), emptyList()))
        assertEquals("T", metadata.title)
        assertEquals("A", metadata.artist)
        assertEquals("B", metadata.album)
        assertEquals(3, metadata.tags.size)
        val data = listOf(SessionData("com.example.title", "de", "Nacht"))
        assertEquals(Metadata(sessionData = data), interpreter.metadata(null, data))
        val album = interpreter.metadata(News.About(1, mapOf("album_artist" to "A"), emptyList()))
        assertEquals("A", album.artist)
    }

    // Data with a date

    @Test
    fun aDateRangeBecomesAnEvent() {
        val attributes = """ID="ad-1",CLASS="com.example.show",START-DATE="2026-01-01T00:00:00Z",X-NAME="a,b=c",X-SIZE=5"""
        val event = range(kind = "com.example.show", attributes).toEvent(media)
        assertEquals(media, event.media)
        assertEquals("com.example.show", event.scheme)
        assertEquals("ad-1", event.id)
        assertEquals(10.seconds, event.start)
        assertEquals(30.seconds, event.duration)
        assertEquals("a,b=c", event.values["X-NAME"])
        assertEquals("5", event.values["X-SIZE"])
        assertNull(event.data)
    }

    @Test
    fun aSpliceComesAsBytes() {
        for (name in listOf("SCTE35-OUT", "SCTE35-IN", "SCTE35-CMD")) {
            val event = range(kind = null, """ID="ad-1",$name=0xFC3025""").toEvent(media)
            assertEquals("urn:scte:scte35:2013:bin", event.scheme)
            assertContentEquals(byteArrayOf(0xFC.toByte(), 0x30, 0x25), event.data)
        }
    }

    @Test
    fun whatIsNoNumberHasNoBytes() {
        for (value in listOf("0xFC3", "0xZZ", "hello", "")) {
            assertNull(range(kind = null, """ID="ad-1",SCTE35-OUT=$value""").toEvent(media).data)
        }
    }

    @Test
    fun withoutAClassTheNameOfTheTagHasToDo() {
        assertEquals("EXT-X-DATERANGE", range(kind = null, """ID="ad-1"""").toEvent(media).scheme)
    }

    private fun range(kind: String?, attributes: String) =
        News.Range(1, 10.seconds, "ad-1", kind, date = 5.seconds, duration = 30.seconds, attributes)
}
