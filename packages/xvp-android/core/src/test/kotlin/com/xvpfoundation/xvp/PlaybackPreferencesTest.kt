package com.xvpfoundation.xvp

import kotlin.random.Random
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertNull
import kotlin.time.Duration.Companion.INFINITE
import kotlin.time.Duration.Companion.ZERO
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

class PlaybackPreferencesTest {

    @Test
    fun whatALiveStreamKeepsHasLimits() {
        assertEquals(25.seconds, PlaybackPreferences().liveReplay)
        assertEquals(5.seconds, PlaybackPreferences(liveReplay = ZERO).liveReplay)
        assertEquals(2.minutes, PlaybackPreferences(liveReplay = INFINITE).liveReplay)
        assertEquals(40.seconds, PlaybackPreferences().copy(liveReplay = 40.seconds).liveReplay)
    }

    @Test
    fun theDeviceDecidesAtFirst() {
        val preferences = PlaybackPreferences()
        assertEquals(emptyList(), preferences.audioLanguages)
        assertEquals(SubtitlePreference.System, preferences.subtitles)
        assertEquals(true, preferences.allowsHdr)
    }

    @Test
    fun aSavedTextBringsThemBack() {
        val all =
            listOf(
                PlaybackPreferences(),
                PlaybackPreferences(
                    audioLanguages = listOf("de", "pt-BR", "a,b&c=d%2C ä"),
                    subtitles = SubtitlePreference.Always(listOf("en"), prefersCaptions = true),
                    prefersAudioDescription = true,
                    maxHeight = 1080,
                    maxHeightOnMetered = 480,
                    maxBitrate = 5_000_000_000,
                    allowsHdr = false,
                    liveDistance = 12.5.seconds,
                    liveReplay = 2.minutes,
                    prefersSoftware = true,
                    skipsFailedItems = true,
                    matchesFrameRate = false,
                ),
                PlaybackPreferences(subtitles = SubtitlePreference.Always()),
                PlaybackPreferences(subtitles = SubtitlePreference.ForcedOnly, liveDistance = INFINITE),
            )
        for (preferences in all) assertEquals(preferences, PlaybackPreferences.decode(preferences.encode()))
    }

    /** Apps have saved these. If this fails, their viewers lose what they like. */
    @Test
    fun aTextOfAnEarlierReleaseStaysReadable() {
        assertEquals(PlaybackPreferences(), PlaybackPreferences.decode("1"))
        val text =
            "1&audioLanguages=de,pt-BR&subtitles=always&subtitleLanguages=en&prefersCaptions=true" +
                "&prefersAudioDescription=true&maxHeight=1080&maxHeightOnMetered=480&maxBitrate=5000000000" +
                "&allowsHdr=false&liveDistance=PT12.500S&liveReplay=PT2M&prefersSoftware=true&skipsFailedItems=true" +
                "&matchesFrameRate=false"
        val preferences =
            PlaybackPreferences(
                listOf("de", "pt-BR"),
                SubtitlePreference.Always(listOf("en"), prefersCaptions = true),
                prefersAudioDescription = true,
                maxHeight = 1080,
                maxHeightOnMetered = 480,
                maxBitrate = 5_000_000_000,
                allowsHdr = false,
                liveDistance = 12.5.seconds,
                liveReplay = 2.minutes,
                prefersSoftware = true,
                skipsFailedItems = true,
                matchesFrameRate = false,
            )
        assertEquals(preferences, PlaybackPreferences.decode(text))
        assertEquals(text, preferences.encode())
        assertEquals(SubtitlePreference.ForcedOnly, PlaybackPreferences.decode("1&subtitles=forced")?.subtitles)
    }

    @Test
    fun whatALaterReleaseHasWrittenIsLeftOut() {
        val text = "1&color=red&maxHeight=720&subtitles=karaoke&flag&=&"
        assertEquals(PlaybackPreferences(maxHeight = 720), PlaybackPreferences.decode(text))
    }

    @Test
    fun anyOtherTextIsNone() {
        val texts =
            listOf(null, "", " ", "{}", "2&maxHeight=720", "maxHeight=720", "10", "1 ") +
                listOf("maxHeight=high", "maxBitrate=", "allowsHdr=1", "liveReplay=25", "audioLanguages=%", "audioLanguages=%zz")
                    .map { "1&$it" }
        for (text in texts) assertNull(PlaybackPreferences.decode(text), text)
    }

    @Test
    fun aDamagedTextIsNoneOrAnotherOne() {
        val text =
            PlaybackPreferences(listOf("de", "pt-BR"), SubtitlePreference.Always(listOf("ä")), maxBitrate = 5, liveDistance = 12.5.seconds)
                .encode()
        val random = Random(0)
        repeat(20_000) {
            val damaged = StringBuilder(text)
            repeat(random.nextInt(1, 6)) {
                val at = random.nextInt(damaged.length)
                val letter = "09PTSM.-+%&=,xä\u0000\uD800 ".random(random)
                if (random.nextBoolean()) damaged.setCharAt(at, letter) else damaged.insert(at, letter)
            }
            // It says so, and does not throw.
            val _ = PlaybackPreferences.decode(damaged.substring(0, random.nextInt(damaged.length + 1)))
        }
    }

    @Test
    fun subtitlesInOneLanguageAreNotThoseInAnother() {
        assertEquals(SubtitlePreference.Always(listOf("de")), SubtitlePreference.Always(listOf("de")))
        assertNotEquals(SubtitlePreference.Always(listOf("de")), SubtitlePreference.Always(listOf("en")))
        assertNotEquals<SubtitlePreference>(SubtitlePreference.Always(), SubtitlePreference.System)
    }
}
