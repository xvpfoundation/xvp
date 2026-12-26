package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds

class SurroundingsTest {

    private val home = Surroundings(languages = listOf("de-DE", "en-US"))

    private fun wishes(
        preferences: PlaybackPreferences = PlaybackPreferences(),
        surroundings: Surroundings = home,
        view: ViewSize? = null,
    ) = preferences.wishes(surroundings, view)

    @Test
    fun theDeviceKnowsTheLanguages() {
        assertEquals(listOf("de-DE", "en-US"), wishes().languages)
        assertEquals(listOf("ja"), wishes(PlaybackPreferences(audioLanguages = listOf("ja"))).languages)
    }

    @Test
    fun withoutCaptionsOnlyAForeignFilmHasSubtitles() =
        assertEquals(SubtitleRules(listOf("de-DE", "en-US")), wishes().subtitles)

    @Test
    fun captionsOfTheDeviceAreForEverything() {
        val deaf = home.copy(wantsCaptions = true)
        assertEquals(
            SubtitleRules(listOf("de-DE", "en-US"), always = true, prefersCaptions = true),
            wishes(surroundings = deaf).subtitles,
        )
        assertEquals(
            listOf("en-US", "de-DE"),
            wishes(surroundings = deaf.copy(captionLanguage = "en-US")).subtitles.languages,
        )
        // Whoever asks for something else gets that.
        val forced = PlaybackPreferences(subtitles = SubtitlePreference.ForcedOnly)
        assertEquals(SubtitleRules(home.languages, onlyForced = true), wishes(forced, deaf).subtitles)
    }

    @Test
    fun anAppCanAlwaysShowSubtitles() {
        val always = PlaybackPreferences(subtitles = SubtitlePreference.Always(listOf("ar"), prefersCaptions = true))
        assertEquals(SubtitleRules(listOf("ar"), always = true, prefersCaptions = true), wishes(always).subtitles)
        val any = PlaybackPreferences(subtitles = SubtitlePreference.Always())
        assertEquals(SubtitleRules(home.languages, always = true), wishes(any).subtitles)
    }

    @Test
    fun aNetworkThatCostsMoneyHasALimitOfItsOwn() {
        val preferences = PlaybackPreferences(maxHeight = 1080, maxHeightOnMetered = 720)
        val metered = home.copy(isMetered = true)
        assertEquals(1080, wishes(preferences).maxHeight)
        assertEquals(720, wishes(preferences, metered).maxHeight)
        assertEquals(480, wishes(preferences.copy(maxHeight = 480), metered).maxHeight)
        assertEquals(1080, wishes(preferences.copy(maxHeightOnMetered = null), metered).maxHeight)
        assertEquals(null, wishes(surroundings = metered).maxHeight)
    }

    @Test
    fun hdrNeedsAScreenAndAnAppThatWantsIt() {
        val bright = home.copy(showsHdr = true)
        assertFalse(wishes().allowsHdr)
        assertTrue(wishes(surroundings = bright).allowsHdr)
        assertFalse(wishes(PlaybackPreferences(allowsHdr = false), bright).allowsHdr)
    }

    @Test
    fun aDisplayGoesDarkOnlyIfTheViewerAndTheAppAllowIt() {
        val television = home.copy(matchesFrameRate = true)
        assertFalse(wishes().matchesFrameRate)
        assertTrue(wishes(surroundings = television).matchesFrameRate)
        assertFalse(wishes(PlaybackPreferences(matchesFrameRate = false), television).matchesFrameRate)
    }

    @Test
    fun theAppOrTheDeviceCanAskForDescriptions() {
        assertEquals(false, wishes().hasDescription)
        assertEquals(true, wishes(PlaybackPreferences(prefersAudioDescription = true)).hasDescription)
        assertEquals(true, wishes(surroundings = home.copy(wantsDescription = true)).hasDescription)
    }

    @Test
    fun theRestGoesThrough() {
        val preferences =
            PlaybackPreferences(
                maxBitrate = 5_000_000,
                liveDistance = 3.seconds,
                liveReplay = 60.seconds,
                prefersSoftware = true,
            )
        val wishes = wishes(preferences, view = ViewSize(1280, 720))
        assertEquals(1280 to 720, wishes.surface)
        assertEquals(5_000_000, wishes.maxBitrate)
        assertEquals(3.seconds, wishes.liveDistance)
        assertEquals(60, wishes.history)
        assertTrue(wishes.prefersSoftware)
    }
}
