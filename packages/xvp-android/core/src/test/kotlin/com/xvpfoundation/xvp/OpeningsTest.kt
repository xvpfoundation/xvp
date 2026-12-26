package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

class OpeningsTest {

    private val media = Media("https://example.com/film.mp4")

    @Test
    fun itSaysWhatTheAppHasSaid() {
        val media =
            Media(
                "https://example.com/film",
                backups = listOf("https://example.org/film"),
                subtitles =
                    listOf(SubtitleFile("https://example.com/de.vtt", "de", "Deutsch", isForced = true, isCaptions = true)),
                playsAds = false,
            )
        val opening = media.opening(7, 5.seconds)
        assertEquals(7, opening.item)
        assertEquals("https://example.com/film", opening.address)
        assertEquals(listOf("https://example.org/film"), opening.backups)
        assertEquals(5.seconds, opening.start)
        assertNull(opening.end)
        assertNull(opening.clientData)
        assertFalse(opening.playsAds)
        val script = Opening.Script("https://example.com/de.vtt", "Deutsch", "de", isForced = true, isCaptions = true)
        assertEquals(listOf(script), opening.scripts)
    }

    @Test
    fun aClipBeginsAndEndsWhereItSays() {
        val clip = media.copy(clip = 60.seconds..90.seconds)
        assertEquals(60.seconds, clip.opening(1, null).start)
        assertEquals(90.seconds, clip.opening(1, null).end)
        assertEquals(70.seconds, clip.opening(1, 70.seconds).start)
        assertEquals(60.seconds, clip.opening(1, 5.seconds).start)
        assertEquals(90.seconds, clip.opening(1, 5.minutes).start)
        assertNull(media.copy(clip = 60.seconds..Duration.INFINITE).opening(1, null).end)
    }

    @Test
    fun withoutAPlaceRustDecides() {
        assertNull(media.opening(1, null).start)
    }

    @Test
    fun eachViewingIsASessionOfItsOwn() {
        val media = media.copy(cmcd = Cmcd("film"))
        val first = assertNotNull(media.opening(1, null).clientData)
        val second = assertNotNull(media.opening(2, null).clientData)
        assertEquals("film", first.content)
        assertNotEquals(first.session, second.session)
        assertEquals("mine", media.copy(cmcd = Cmcd("film", "mine")).opening(1, null).clientData?.session)
    }

    @Test
    fun theTypeSaysWhatItIs() {
        fun kindOf(type: String?) = media.copy(mimeType = type).opening(1, null).kind
        assertEquals(Opening.Kind.Unknown, kindOf(null))
        assertEquals(Opening.Kind.Stream, kindOf("application/x-mpegURL"))
        assertEquals(Opening.Kind.Stream, kindOf("application/vnd.apple.mpegurl; charset=utf-8"))
        assertEquals(Opening.Kind.Stream, kindOf("audio/mpegurl"))
        assertEquals(Opening.Kind.Stream, kindOf("application/dash+xml"))
        assertEquals(Opening.Kind.Film, kindOf("video/mp4"))
        assertEquals(Opening.Kind.Film, kindOf("audio/mpeg"))
        assertEquals(Opening.Kind.Unknown, kindOf("application/octet-stream"))
    }

    @Test
    fun aTitleOrATokenInTheAddressChangesNothingForTheEngine() {
        val subtitles = listOf(SubtitleFile("https://example.com/de.vtt?token=1", "de"))
        val media = media.copy(subtitles = subtitles)
        val others =
            listOf(
                media.copy(title = "Film"),
                media.copy(uri = "https://example.com/film.mp4?token=2"),
                media.copy(headers = mapOf("Authorization" to "2")),
                media.copy(subtitles = listOf(SubtitleFile("https://example.com/de.vtt?token=2", "de"))),
                media.copy(chapters = listOf(Chapter("One", Duration.ZERO))),
            )
        for (other in others) assertTrue(media.goesOnAs(other), "$other")
    }

    @Test
    fun anotherPartOrOtherSubtitlesNeedANewOpening() {
        val media = media.copy(subtitles = listOf(SubtitleFile("https://example.com/de.vtt", "de")))
        val others =
            listOf(
                media.copy(clip = 1.seconds..2.seconds),
                media.copy(playsAds = false),
                media.copy(subtitles = emptyList()),
                media.copy(subtitles = listOf(SubtitleFile("https://example.com/de.vtt", "en"))),
                media.copy(subtitles = media.subtitles + media.subtitles),
            )
        for (other in others) assertFalse(media.goesOnAs(other), "$other")
    }
}
