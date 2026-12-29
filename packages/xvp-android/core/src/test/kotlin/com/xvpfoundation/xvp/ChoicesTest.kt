package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds

class ChoicesTest {

    private val english = Track.Audio("en", language = "en")
    private val german = Track.Audio("de", language = "de")
    private val inside = Track.Subtitles("cc", language = "en")
    private val forced = Track.Subtitles("forced", language = "en", isForced = true)
    private val file = Track.Subtitles("file", language = "de")
    private val low = Track.Video("low")
    private val high = Track.Video("high")
    private val dolby = Track.Video("dolby")
    private val offered =
        Offered(
            video = listOf(high, low),
            pictures = listOf(1, 0),
            audio = listOf(english, german),
            subtitles = listOf(inside, forced, file),
            inside = 2,
            unsupported = listOf(dolby),
        )
    private val choices = Choices().also { it.offer(offered) }

    @Test
    fun whatRustPlaysIsCurrent() {
        choices.hear(News.Chosen(1, Lane.Picture, 0))
        choices.hear(News.Chosen(1, Lane.Sound, 1))
        choices.hear(News.SubtitlesOn(1, 2))
        val tracks = choices.tracks()
        assertEquals(low, tracks.currentVideo)
        assertNull(tracks.selectedVideo)
        assertEquals(german, tracks.currentAudio)
        assertEquals(file, tracks.currentSubtitles)
    }

    /** A menu shows the mark at once, although Rust needs a moment. */
    @Test
    fun aChoiceShowsAtOnceAndDoesNotFlicker() {
        choices.hear(News.Chosen(1, Lane.Sound, 0))
        choices.hear(News.SubtitlesOn(1, 0))
        choices.audio = german
        choices.subtitles = file
        assertEquals(german, choices.tracks().currentAudio)
        assertEquals(file, choices.tracks().currentSubtitles)
        // This was on its way already.
        choices.hear(News.Chosen(1, Lane.Sound, 0))
        choices.hear(News.SubtitlesOn(1, null))
        assertEquals(german, choices.tracks().currentAudio)
        assertEquals(file, choices.tracks().currentSubtitles)
        choices.hear(News.Chosen(1, Lane.Sound, 1))
        choices.hear(News.SubtitlesOn(1, 2))
        // And this one comes later, for example because nothing decodes the other.
        choices.hear(News.Chosen(1, Lane.Sound, 0))
        assertEquals(english, choices.tracks().currentAudio)
    }

    @Test
    fun anOldReplyCannotUndoTheNewPairOfLanguages() {
        choices.subtitles = inside
        choices.second = file
        // The reply to a previous choice arrives after the viewer has swapped the tracks.
        choices.hear(News.SubtitlesOn(1, 2))
        assertEquals(inside, choices.currentSubtitles)
        assertEquals(file, choices.tracks().secondSubtitles)
        choices.hear(News.SubtitlesOn(1, 0))
        assertEquals(2, choices.showSubtitles().second)
        // A later fallback to the file as the first language must still remove the duplicate.
        choices.hear(News.SubtitlesOn(1, 2))
        assertEquals(file, choices.currentSubtitles)
        assertNull(choices.tracks().secondSubtitles)
    }

    @Test
    fun whoSwitchesSubtitlesOffSeesNoneAtOnce() {
        choices.hear(News.SubtitlesOn(1, 0))
        choices.hidesSubtitles = true
        assertNull(choices.tracks().currentSubtitles)
        // Except for those that everybody should read.
        choices.hear(News.SubtitlesOn(1, 1))
        assertEquals(forced, choices.tracks().currentSubtitles)
    }

    @Test
    fun soundThatNothingDecodesIsUnsupported() {
        choices.hear(News.Chosen(1, Lane.Sound, 0))
        assertEquals(listOf(dolby), choices.tracks().unsupported)
        // Now also the last decoder for this one has given up.
        choices.hearMute()
        assertEquals(listOf(dolby, english), choices.tracks().unsupported)
        assertEquals(listOf(german), choices.tracks().audio)
        assertNull(choices.tracks().currentAudio)
        choices.hear(News.Chosen(1, Lane.Sound, 1))
        assertEquals(german, choices.tracks().currentAudio)
        // Another connection can bring something that works.
        choices.offer(offered)
        assertEquals(listOf(dolby), choices.tracks().unsupported)
        assertEquals(listOf(english, german), choices.tracks().audio)
    }

    @Test
    fun theSameTracksComeBackWhileNothingChanges() {
        choices.hear(News.Chosen(1, Lane.Sound, 0))
        val tracks = choices.tracks()
        choices.hear(News.Chosen(1, Lane.Sound, 0))
        choices.subtitleDelay = 1.seconds
        assertSame(tracks, choices.tracks())
        choices.hear(News.Chosen(1, Lane.Sound, 1))
        assertSame(tracks.audio, choices.tracks().audio)
        assertSame(tracks.video, choices.tracks().video)
        assertSame(tracks.subtitles, choices.tracks().subtitles)
    }

    // What the engine hears

    @Test
    fun whoeverHasChosenNothingSaysNothing() {
        assertEquals(emptyList(), choices.commands())
    }

    @Test
    fun aNewOpeningHearsAllChoices() {
        choices.video = low
        choices.audio = german
        choices.subtitles = inside
        choices.second = file
        choices.subtitleDelay = 2.seconds
        choices.repeatedRange = 1.seconds..5.seconds
        val expected =
            listOf(
                Command.Select(Lane.Picture, 0),
                Command.Select(Lane.Sound, 1),
                Command.ShowSubtitles(SubtitleChoice.Track(0), second = 2, delay = 2.seconds),
                Command.SetRepeatedRange(1.seconds..5.seconds),
            )
        assertEquals(expected, choices.commands())
        // The same after a failure, where nobody knows the offer at first.
        val again = Choices(choices)
        assertEquals(
            listOf(
                Command.ShowSubtitles(SubtitleChoice.Automatic, delay = 2.seconds),
                Command.SetRepeatedRange(1.seconds..5.seconds),
            ),
            again.commands(),
        )
        again.offer(offered)
        assertEquals(expected, again.commands())
    }

    @Test
    fun aTrackThatIsGoneIsNotAskedFor() {
        choices.audio = german
        choices.offer(Offered(audio = listOf(english)))
        choices.hear(News.Chosen(1, Lane.Sound, 0))
        assertEquals(emptyList(), choices.commands())
        assertEquals(english, choices.tracks().currentAudio)
    }

    // What the viewer likes

    @Test
    fun theLanguageOfTheSoundGoesToTheFront() {
        val before = PlaybackPreferences(audioLanguages = listOf("en", "de", "fr"))
        assertEquals(listOf("de", "en", "fr"), before.liking(german).audioLanguages)
        assertEquals(listOf("en", "de", "fr"), before.liking(english).audioLanguages)
        assertEquals(listOf("en", "de", "fr"), before.liking(Track.Audio("x")).audioLanguages)
        val description = Track.Audio("ad", language = "de", isDescription = true)
        assertTrue(before.liking(description).prefersAudioDescription)
        assertEquals(false, before.liking(description).liking(german).prefersAudioDescription)
    }

    @Test
    fun theLanguageOfTheSubtitlesGoesToTheFront() {
        val captions = Track.Subtitles("x", language = "en", isCaptions = true)
        val first = PlaybackPreferences().liking(file)
        assertEquals(SubtitlePreference.Always(listOf("de")), first.subtitles)
        val second = first.liking(captions)
        assertEquals(SubtitlePreference.Always(listOf("en", "de"), prefersCaptions = true), second.subtitles)
        assertEquals(SubtitlePreference.ForcedOnly, second.liking(null).subtitles)
    }
}
