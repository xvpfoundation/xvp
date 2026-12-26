package com.xvpfoundation.xvp

import android.content.res.Configuration
import java.util.Locale
import kotlin.test.Test
import kotlin.test.assertEquals
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class TrackNamesTest {

    @Test
    fun aQualityHasTheNameThatPeopleUse() {
        val names =
            listOf(
                VideoSize(3840, 2160) to "4K",
                VideoSize(4096, 2160) to "4K",
                VideoSize(7680, 4320) to "8K",
                VideoSize(2560, 1440) to "1440p",
                VideoSize(1920, 1080) to "1080p",
                VideoSize(1280, 720) to "720p",
                VideoSize(854, 480) to "480p",
                VideoSize(640, 360) to "360p",
                // Films that are lower than the screen
                VideoSize(3840, 1600) to "4K",
                VideoSize(4096, 1716) to "4K",
                VideoSize(1998, 1080) to "1080p",
                VideoSize(1920, 800) to "1080p",
                VideoSize(1280, 534) to "720p",
                VideoSize(854, 356) to "480p",
                VideoSize(640, 266) to "360p",
                // Old television
                VideoSize(1440, 1080) to "1080p",
                VideoSize(720, 576) to "576p",
                VideoSize(640, 480) to "480p",
                // From a phone
                VideoSize(1080, 1920) to "1080p",
                VideoSize(1080, 2400) to "1080p",
                VideoSize(720, 1280) to "720p",
                // A little off, and far off
                VideoSize(1916, 1076) to "1080p",
                VideoSize(500, 500) to "500p",
            )
        for ((size, name) in names) assertEquals(name, name(Track.Video("1", size = size)), "$size")
    }

    @Test
    fun aQualityNamesOnlyWhatIsSpecial() {
        val size = VideoSize(1920, 1080)
        assertEquals("1080p HDR", name(Track.Video("1", size = size, dynamicRange = DynamicRange.Hdr10)))
        assertEquals("1080p HDR", name(Track.Video("1", size = size, dynamicRange = DynamicRange.Hlg)))
        assertEquals("1080p Dolby Vision", name(Track.Video("1", size = size, dynamicRange = DynamicRange.DolbyVision)))
        assertEquals("1080p", name(Track.Video("1", size = size, frameRate = 23.976f)))
        assertEquals("1080p", name(Track.Video("1", size = size, frameRate = 29.97f)))
        assertEquals("1080p60", name(Track.Video("1", size = size, frameRate = 59.94f)))
        val all = Track.Video("1", null, "video/hevc", VideoSize(3840, 2160), 50f, 9, DynamicRange.Hdr10)
        assertEquals("4K50 HDR", name(all))
    }

    @Test
    fun theNameFromTheMediaCountsIfItSaysMore() {
        fun name(label: String) = name(Track.Video("1", label, size = VideoSize(1920, 800), frameRate = 60f))
        assertEquals("1080p60", name("1920x800"))
        assertEquals("1080p60", name("1080p"))
        assertEquals("1080p60", name(" "))
        assertEquals("Angle 2, 1080p60", name("Angle 2"))
        assertEquals("1080p60 (little data)", name("1080p60 (little data)"))
        val hdr = Track.Video("1", "1080p HDR", size = VideoSize(1920, 1080), dynamicRange = DynamicRange.Hdr10)
        assertEquals("1080p HDR", name(hdr))
    }

    @Test
    fun aQualityWithoutASizeHasANameToo() {
        assertEquals("Original", name(Track.Video("1", "Original", bitrate = 4_400_000)))
        assertEquals("4.4 Mbit/s", name(Track.Video("1", bitrate = 4_400_000)))
        assertEquals("4,4 Mbit/s", name(Track.Video("1", bitrate = 4_400_000), "de"))
        assertEquals("Unknown quality", name(Track.Video("1")))
    }

    @Test
    fun aLanguageIsNamedInTheWordsOfTheViewer() {
        val german = Track.Audio("1", language = "de")
        assertEquals("German", name(german, "en"))
        assertEquals("Deutsch", name(german, "de"))
        assertEquals("Allemand", name(german, "fr")) // as the first word of a line
        assertEquals("Alemán", name(german, "es"))
        assertEquals("الألمانية", name(german, "ar"))
        assertEquals("ドイツ語", name(german, "ja")) // Android knows it, although we have no texts in Japanese
        assertEquals("Brazilian Portuguese", name(Track.Audio("1", language = "pt-BR")))
        assertEquals("Brazilian Portuguese", name(Track.Audio("1", language = "pt_BR")))
        assertEquals("Simplified Chinese", name(Track.Audio("1", language = "zh-Hans")))
        assertEquals("German", name(Track.Audio("1", language = "deu"))) // as in MP4
    }

    @Test
    fun aLanguageThatNobodyKnowsDoesNotShow() {
        for (language in listOf(null, "", "und", "mul", "mis", "zxx", "UND", "und-Latn", "?")) {
            assertEquals("Unknown language", name(Track.Audio("1", language = language)), "$language")
            assertEquals("Unbekannte Sprache", name(Track.Subtitles("1", language = language), "de"), "$language")
            assertEquals("Commentary", name(Track.Audio("1", "Commentary", language = language)), "$language")
            assertEquals("5.1", name(Track.Audio("1", language = language, channels = 6)), "$language")
        }
    }

    @Test
    fun soundSaysHowManySpeakersItIsFor() {
        fun name(channels: Int, language: String? = "en") =
            name(Track.Audio("1", language = language, channels = channels))
        assertEquals("English", name(1))
        assertEquals("English", name(2))
        assertEquals("English, Surround", name(4))
        assertEquals("English, 5.1", name(6))
        assertEquals("English, 7.1", name(8))
        assertEquals("Mono", name(1, language = null))
        assertEquals("Stereo", name(2, language = null))
        assertEquals("الإنجليزية، 5.1", name(Track.Audio("1", language = "en", channels = 6), "ar"))
    }

    @Test
    fun aLabelThatOnlyNamesTheLanguageIsLeftOut() {
        fun name(label: String, language: String) = name(Track.Audio("1", label, language = language), "de")
        assertEquals("Englisch", name("English", "en"))
        assertEquals("Englisch", name("ENGLISH", "en"))
        assertEquals("Englisch", name("en", "en"))
        assertEquals("Spanisch", name("español", "es"))
        assertEquals("Portugiesisch (Brasilien)", name("Portuguese (Brazil)", "pt-BR"))
        assertEquals("Englisch, Director's commentary", name("Director's commentary", "en"))
        val complete = Track.Audio("1", "English (US) 5.1", language = "en", channels = 6)
        assertEquals("English (US) 5.1", name(complete, "de"))
    }

    @Test
    fun whatIsSpecialStandsInBrackets() {
        assertEquals("Deutsch (erzwungen)", name(Track.Subtitles("1", language = "de", isForced = true), "de"))
        assertEquals("English (CC)", name(Track.Subtitles("1", language = "en", isCaptions = true)))
        assertEquals("Unknown language (forced)", name(Track.Subtitles("1", isForced = true)))
        val description = Track.Audio("1", language = "de", channels = 6, isDescription = true)
        assertEquals("Deutsch (Audiodeskription), 5.1", name(description, "de"))
    }

    @Test
    fun whoMadeATrackStandsThereAsWell() {
        val voice =
            Track.Audio("1", language = "de", channels = 6, isDescription = true, isMachineGenerated = true)
        assertEquals("German (audio description, auto-generated), 5.1", name(voice))
        val captions = Track.Subtitles("1", language = "en", isCaptions = true, isTranslation = true)
        assertEquals("Englisch (CC, Übersetzung)", name(captions, "de"))
        assertEquals("Unknown language (translation)", name(Track.Subtitles("1", isTranslation = true)))
        val said = Track.Subtitles("1", "English (auto-generated)", language = "en", isMachineGenerated = true)
        assertEquals("English (auto-generated)", name(said))
    }

    @Test
    fun whatALabelHasSaidIsNotSaidAgain() {
        fun captions(label: String) = name(Track.Subtitles("1", label, language = "en", isCaptions = true))
        assertEquals("English [CC]", captions("English [CC]"))
        assertEquals("English SDH", captions("English SDH"))
        assertEquals("English (US) (CC)", captions("English (US)"))
        val forced = Track.Subtitles("1", "Français (forcé)", language = "fr", isForced = true)
        assertEquals("Français (forcé)", name(forced))
        val described = Track.Audio("1", "English - Audio Description", language = "en", isDescription = true)
        assertEquals("English - Audio Description", name(described))
    }

    private fun name(track: Track, language: String = "en"): String {
        val app = RuntimeEnvironment.getApplication()
        val configuration = Configuration(app.resources.configuration)
        configuration.setLocale(Locale.forLanguageTag(language))
        return track.displayName(app.createConfigurationContext(configuration))
    }
}
