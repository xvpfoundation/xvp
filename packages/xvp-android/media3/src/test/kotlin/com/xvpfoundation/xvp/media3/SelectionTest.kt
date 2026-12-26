@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.TrackSelectionParameters
import androidx.media3.common.Tracks as Media3Tracks
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.PlaybackPreferences
import com.xvpfoundation.xvp.SubtitlePreference
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.VideoSize
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** What an app of Media3 chooses, takes back, and says without meaning it. */
@RunWith(RobolectricTestRunner::class)
class SelectionTest {
    private val high = Track.Video("v1", size = VideoSize(3840, 2160))
    private val low = Track.Video("v2", size = VideoSize(1280, 720))
    private val german = Track.Audio("a1", language = "de")
    private val english = Track.Audio("a2", language = "en")
    private val germanText = Track.Subtitles("s1", language = "de")
    private val englishText = Track.Subtitles("s2", language = "en")
    private val tracks =
        Tracks(
            video = listOf(high, low),
            audio = listOf(english, german),
            subtitles = listOf(germanText, englishText),
            currentVideo = high,
            currentAudio = english,
        )

    /** The same languages in another item, but its tracks are others. */
    private val otherTracks =
        Tracks(
            audio = listOf(Track.Audio("b1", language = "en"), Track.Audio("b2", language = "de")),
            subtitles = listOf(Track.Subtitles("b3", language = "de"), Track.Subtitles("b4", language = "en")),
        )

    private fun TestScope.stage(vararg ids: String = arrayOf("a")) =
        Stage(this) { SimulatedMedia(tracks = if (it.id == "a") tracks else otherTracks) }.also { it.open(*ids) }

    private fun Stage.choose(change: TrackSelectionParameters.Builder.() -> Unit) {
        player.trackSelectionParameters = player.trackSelectionParameters.buildUpon().apply(change).build()
        settle()
    }

    private fun Stage.pick(track: Track) = choose { setOverrideForType(override(track)) }

    private fun Stage.override(track: Track): TrackSelectionOverride {
        val group = player.currentTracks.groups.first { group -> group.formats().any { it == track.id } }
        return TrackSelectionOverride(group.mediaTrackGroup, group.formats().indexOf(track.id))
    }

    private fun Media3Tracks.Group.formats() = List(length) { getTrackFormat(it).id }

    private val Stage.preferences: PlaybackPreferences
        get() = xvp.state.value.preferences

    private val Stage.current: Tracks
        get() = xvp.state.value.tracks

    @Test
    fun aChosenLanguageStaysInTheNextItemWhateverElseTheAppChanges() = runTest {
        val stage = stage("a", "b")
        stage.xvp.updatePreferences { it.copy(audioLanguages = listOf("en")) }
        stage.pick(german)
        assertEquals(german, stage.current.currentAudio)
        val chosen = stage.preferences.audioLanguages
        assertEquals("de", chosen.first())

        stage.player.seekToNext()
        stage.pass(1.seconds)
        stage.choose { setMaxVideoSize(1920, 1080) }
        assertEquals(1080, stage.preferences.maxHeight)
        assertEquals(chosen, stage.preferences.audioLanguages)
    }

    @Test
    fun whoTakesALanguageBackGetsWhatCountedBefore() = runTest {
        val stage = stage()
        stage.xvp.updatePreferences { it.copy(audioLanguages = listOf("en", "fr")) }
        stage.pick(german)
        // The second choice does not make the first one what it goes back to.
        stage.pick(english)
        stage.pick(german)
        stage.choose { clearOverridesOfType(C.TRACK_TYPE_AUDIO) }
        assertEquals(listOf("en", "fr"), stage.preferences.audioLanguages)
        assertTrue(stage.player.trackSelectionParameters.overrides.isEmpty())
    }

    @Test
    fun subtitlesGoBackToWhatCountedBeforeOnlyIfTheAppTakesThemBack() = runTest {
        val stage = stage("a", "b")
        val before = SubtitlePreference.Always(listOf("fr"))
        stage.xvp.updatePreferences { it.copy(subtitles = before) }
        stage.pick(englishText)
        assertEquals(englishText, stage.current.currentSubtitles)
        val chosen = stage.preferences.subtitles

        stage.player.seekToNext()
        stage.pass(1.seconds)
        stage.choose { setMaxVideoBitrate(5_000_000) }
        assertEquals(chosen, stage.preferences.subtitles)

        stage.pick(otherTracks.subtitles.first())
        stage.choose { clearOverridesOfType(C.TRACK_TYPE_TEXT) }
        assertEquals(chosen, stage.preferences.subtitles)
    }

    @Test
    fun aTrackOfAnotherItemMeansNothing() = runTest {
        val stage = stage()
        val foreign = stage.override(german)
        stage.xvp.updatePreferences { it.copy(audioLanguages = listOf("en")) }
        val other = Stage(this) { SimulatedMedia(tracks = Tracks(audio = listOf(Track.Audio("x", language = "it")))) }
        other.open("b")
        other.choose { addOverride(foreign) }
        assertEquals(emptyList<String>(), other.preferences.audioLanguages)
        assertTrue(other.player.trackSelectionParameters.overrides.isEmpty())
    }

    @Test
    fun severalQualitiesLeaveTheChoiceToThePlayer() = runTest {
        val stage = stage()
        stage.pick(low)
        assertEquals(low, stage.current.selectedVideo)
        val group = stage.player.currentTracks.groups.first { it.type == C.TRACK_TYPE_VIDEO }
        stage.choose { setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, listOf(0, 1))) }
        assertNull(stage.current.selectedVideo)
    }

    @Test
    fun subtitlesThatAreOffComeOnWithALanguageOrATrack() = runTest {
        val stage = stage()
        stage.choose { setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true) }
        assertEquals(SubtitlePreference.ForcedOnly, stage.preferences.subtitles)
        // A track counts for nothing as long as all of its kind are off.
        stage.pick(englishText)
        assertEquals(SubtitlePreference.ForcedOnly, stage.preferences.subtitles)

        stage.choose { setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false).setPreferredTextLanguage("de") }
        assertEquals(SubtitlePreference.Always(listOf("de"), prefersCaptions = false), stage.preferences.subtitles)

        stage.choose { setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true) }
        stage.choose { setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false).setOverrideForType(stage.override(englishText)) }
        assertEquals(englishText, stage.current.currentSubtitles)
    }

    @Test
    fun whatTheViewerHasChosenWithThePlayerItselfIsWhatMedia3Shows() = runTest {
        val stage = stage()
        stage.xvp.selectAudio(german)
        stage.xvp.selectSubtitles(englishText)
        stage.settle()
        val shown = stage.player.currentTracks.groups.filter { it.isSelected }.map { it.getTrackFormat(0).id }
        assertEquals(listOf("v1", "a1", "s2"), shown)

        // An app that hands over the same again has changed nothing.
        val before = stage.preferences
        stage.choose {}
        assertEquals(before, stage.preferences)
        assertEquals(german, stage.current.currentAudio)
        assertEquals(englishText, stage.current.currentSubtitles)
    }
}
