package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import kotlin.time.TimeSource

class OpenItemTest {

    @Test
    fun beforeAnythingIsKnownOnlyAClipHasARange() {
        assertEquals(Duration.ZERO..Duration.ZERO, itemOf(Media("a")).range)
        assertNull(itemOf(Media("a")).duration)
        assertEquals(5.seconds..9.seconds, itemOf(Media("a", clip = 5.seconds..9.seconds)).range)
        // Nobody can draw a bar without an end.
        assertEquals(Duration.ZERO..Duration.ZERO, itemOf(Media("a", clip = 5.seconds..Duration.INFINITE)).range)
    }

    @Test
    fun theRangeIsThatOfTheMediaOrOfTheClip() {
        assertEquals(Duration.ZERO..10.minutes, film().range)
        assertEquals(1.minutes..2.minutes, film(clip = 1.minutes..2.minutes).range)
        assertEquals(1.minutes..10.minutes, film(clip = 1.minutes..Duration.INFINITE).range)
        assertEquals(10.minutes..10.minutes, film(clip = 20.minutes..30.minutes).range)
        assertEquals(10.minutes, film(clip = 1.minutes..2.minutes).duration)
    }

    @Test
    fun aClipThatEndsBeforeItBeginsIsEmpty() {
        val clip = 5.seconds..3.seconds
        assertEquals(5.seconds..5.seconds, itemOf(Media("a", clip = clip)).range)
        assertEquals(5.seconds..5.seconds, film(clip = clip).range)
        assertEquals(5.seconds, film(clip = clip).nearest(4.seconds))
        assertEquals(5.seconds, Media("a", clip = clip).opening(1, start = 1.minutes).start)
    }

    @Test
    fun aBrokenFileHasARangeToo() {
        val broken = itemOf(Media("a", clip = 1.seconds..2.seconds))
        broken.hear(News.Timeline(1, 5.seconds, 3.seconds, isLive = false, Duration.ZERO), Interpreter())
        assertEquals(5.seconds..5.seconds, broken.range)
        assertEquals(Duration.ZERO, broken.duration)
        assertEquals(5.seconds, broken.nearest(4.seconds))
    }

    @Test
    fun aPlaceOutOfRangeIsTheNearestOne() {
        val film = film(clip = 1.minutes..2.minutes)
        assertEquals(1.minutes, film.nearest(Duration.ZERO))
        assertEquals(1.minutes, film.nearest(-Duration.INFINITE))
        assertEquals(90.seconds, film.nearest(90.seconds))
        assertEquals(2.minutes, film.nearest(1.hours))
        assertEquals(2.minutes, film.nearest(Duration.INFINITE))
    }

    @Test
    fun beforeTheEndIsKnownAnyPlaceWillDo() {
        assertEquals(1.hours, itemOf(Media("a")).nearest(1.hours))
        assertEquals(Duration.ZERO, itemOf(Media("a")).nearest(-1.hours))
        assertEquals(9.seconds, itemOf(Media("a", clip = 5.seconds..9.seconds)).nearest(1.hours))
    }

    @Test
    fun aLiveStreamHasAnEdgeAndNoLength() {
        val stream = stream(from = 1.hours, to = 2.hours)
        assertNull(stream.duration)
        assertEquals(2.hours - 10.seconds, stream.liveEdge)
        assertEquals(2.hours - 10.seconds, stream.nearest(3.hours))
        assertEquals(1.hours, stream.nearest(Duration.ZERO))
        assertNull(film().liveEdge)
        // A window that is shorter than the distance.
        assertEquals(1.hours, stream(from = 1.hours, to = 1.hours + 5.seconds).liveEdge)
    }

    @Test
    fun whoeverWasLiveIsLiveAgain() {
        val stream = stream(from = 1.hours, to = 2.hours)
        assertEquals(Duration.INFINITE, stream.again(2.hours - 12.seconds))
        assertEquals(90.minutes, stream.again(90.minutes))
        assertEquals(9.minutes + 59.seconds, film().again(9.minutes + 59.seconds))
    }

    @Test
    fun aPartToRepeatIsNeverTooShort() {
        val film = film()
        assertEquals(1.minutes..2.minutes, film.repeatable(1.minutes..2.minutes))
        assertEquals(1.minutes..(1.minutes + 100.milliseconds), film.repeatable(1.minutes..1.minutes))
        assertEquals(1.minutes..(1.minutes + 100.milliseconds), film.repeatable(1.minutes..30.seconds))
        assertEquals((10.minutes - 100.milliseconds)..10.minutes, film.repeatable(10.minutes..11.minutes))
        assertEquals(Duration.ZERO..10.minutes, film.repeatable(-Duration.INFINITE..Duration.INFINITE))
        assertEquals(5.seconds..9.seconds, itemOf(Media("a")).repeatable(5.seconds..9.seconds))
    }

    @Test
    fun theAppKnowsTheTitleBetterThanTheFile() {
        val item = itemOf(Media("a", title = "Mine"))
        item.hear(News.About(1, mapOf("title" to "Theirs", "artist" to "Them"), emptyList()), Interpreter())
        assertEquals("Mine", item.metadata().title)
        assertEquals("Them", item.metadata().artist)
        assertEquals("Theirs", item.metadata().tags["title"])
        assertSame(item.metadata(), item.metadata())
    }

    @Test
    fun theAppKnowsTheChaptersBetterThanTheFile() {
        val about = News.About(1, emptyMap(), listOf(News.About.Chapter(0.seconds, 9.seconds, "Theirs")))
        val mine = listOf(Chapter("Mine", 0.seconds))
        assertEquals(mine, itemOf(Media("a", chapters = mine)).also { it.hear(about, Interpreter()) }.chapters)
        val item = itemOf(Media("a")).also { it.hear(about, Interpreter()) }
        assertEquals(listOf(Chapter("Theirs", 0.seconds, 9.seconds)), item.chapters)
        assertSame(item.chapters, item.chapters)
    }

    @Test
    fun theShapeStaysWhenTheQualityChanges() {
        val item = itemOf(Media("a"))
        fun hear(width: Int, height: Int) = item.hear(News.PictureSize(1, width, height), Interpreter())
        hear(1920, 1080)
        hear(640, 360)
        hear(426, 240) // a rounded pixel
        assertEquals(VideoSize(1920, 1080), item.videoSize)
        hear(720, 576)
        assertEquals(VideoSize(720, 576), item.videoSize)
    }

    @Test
    fun aDateCountsFrom1970() {
        val item = itemOf(Media("a"))
        item.hear(News.Date(1, 1_767_225_600.seconds), Interpreter())
        assertEquals(Instant.parse("2026-01-01T00:00:00Z"), item.startDate)
        item.hear(News.Date(1, null), Interpreter())
        assertNull(item.startDate)
    }

    @Test
    fun anItemIsOpenOnceTheEngineHasHeardOfIt() {
        val item = itemOf(Media("a"))
        assertNull(item.number)
        item.opening = item.media.opening(4, null)
        assertTrue(item.isOpen)
        assertEquals(4, item.number)
    }

    private fun film(clip: ClosedRange<Duration>? = null) =
        itemOf(Media("a", clip = clip)).also {
            it.hear(News.Timeline(1, Duration.ZERO, 10.minutes, isLive = false, Duration.ZERO), Interpreter())
        }

    private fun stream(from: Duration, to: Duration) =
        itemOf(Media("a")).also { it.hear(News.Timeline(1, from, to, isLive = true, 10.seconds), Interpreter()) }

    private fun itemOf(media: Media) = OpenItem(Entry(media), TimeSource.Monotonic.markNow())
}
