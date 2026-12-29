package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest

/** How long a setting lasts, see section 6.5 of the plan for the API, and what it does. */
@OptIn(InternalXvpApi::class)
class SettingsTest {

    private val low = Track.Video("low", size = VideoSize(640, 360))
    private val high = Track.Video("high", size = VideoSize(1920, 1080))
    private val english = Track.Audio("en", language = "en")
    private val german = Track.Audio("de", language = "de")
    private val description = Track.Audio("de-ad", language = "de", isDescription = true)
    private val englishText = Track.Subtitles("en-text", language = "en")
    private val germanText = Track.Subtitles("de-text", language = "de")
    private val forced = Track.Subtitles("forced", language = "en", isForced = true)
    private val tracks =
        Tracks(
            video = listOf(high, low),
            audio = listOf(english, german, description),
            subtitles = listOf(englishText, germanText, forced),
        )

    @Test
    fun whatIsSetForThePlayerStays() = runTest {
        val simulation = playing()
        with(simulation.player) {
            setSpeed(1.5f)
            setVolume(0.25f)
            setMuted(true)
            setRepeat(Repeat.All)
            setAudioDelay(200.milliseconds)
            updateAudioEffects { it.copy(equalizer = listOf(3f)) }
            updateAudioEffects { it.copy(pitch = 2f) }
        }
        simulation.player.next()
        simulation.pass(1.seconds)
        with(simulation.state) {
            assertEquals("b", media?.id)
            assertEquals(1.5f, speed)
            assertEquals(0.25f, volume)
            assertTrue(isMuted)
            assertEquals(Repeat.All, queue.repeat)
            assertEquals(200.milliseconds, audioDelay)
            assertEquals(AudioEffects(pitch = 2f, equalizer = listOf(3f)), audioEffects)
        }
        // The engine hears of it again, because nothing is left of the item before.
        val open = simulation.wire.said.indexOfLast { it is Wire.Open }
        assertEquals(1.5, (simulation.wire.said[open] as Wire.Open).opening.rate)
        val after = simulation.wire.said.drop(open)
        assertTrue(Wire.Send(Command.SetVolume(0.0)) in after)
        assertTrue(Wire.Send(Command.SetAudioDelay(200.milliseconds)) in after)
        assertTrue(Wire.Send(Command.SetEffects(simulation.state.audioEffects)) in after)
        assertEquals(900.milliseconds * 1.5, simulation.player.position())
    }

    @Test
    fun eachLanguageCanOnlyBeChosenOnce() = runTest {
        val simulation = playing()
        val player = simulation.player
        player.selectSubtitles(englishText)
        simulation.settle()
        assertEquals(listOf(germanText), player.availableSecondSubtitles())
        player.selectSecondSubtitles(forced)
        assertNull(simulation.state.tracks.secondSubtitles)
        player.selectSecondSubtitles(englishText)
        assertNull(simulation.state.tracks.secondSubtitles)
        player.selectSecondSubtitles(germanText)
        assertEquals(germanText, simulation.state.tracks.secondSubtitles)
        player.selectSubtitles(germanText)
        simulation.settle()
        assertNull(simulation.state.tracks.secondSubtitles)
        assertEquals(germanText, simulation.state.tracks.currentSubtitles)
    }

    @Test
    fun whatIsChosenForAnItemEndsWithIt() = runTest {
        val simulation = playing()
        with(simulation.player) {
            selectVideo(low)
            setRepeatedRange(5.seconds..9.seconds)
            setSubtitleDelay(2.seconds)
            selectSecondSubtitles(germanText)
        }
        simulation.settle()
        with(simulation.state) {
            assertEquals(low, tracks.selectedVideo)
            assertEquals(low, tracks.currentVideo)
            assertEquals(5.seconds..9.seconds, repeatedRange)
            assertEquals(2.seconds, subtitleDelay)
            assertEquals(germanText, tracks.secondSubtitles)
        }
        simulation.player.next()
        // At once, and not only when the next one has loaded.
        with(simulation.state) {
            assertEquals(Tracks(), tracks)
            assertNull(repeatedRange)
            assertEquals(Duration.ZERO, subtitleDelay)
        }
        simulation.pass(1.seconds)
        with(simulation.state) {
            assertNull(tracks.selectedVideo)
            assertEquals(high, tracks.currentVideo)
            assertNull(tracks.secondSubtitles)
        }
    }

    /** It is the same item, and the viewer has chosen all this for it. */
    @Test
    fun aFailureTakesNothingAway() = runTest {
        val simulation = playing()
        with(simulation.player) {
            selectVideo(low)
            selectAudio(german)
            selectSubtitles(englishText)
            setRepeatedRange(1.minutes..2.minutes)
            setSubtitleDelay(2.seconds)
        }
        simulation.settle()
        simulation.engine.fail(XvpException.Network())
        simulation.player.play()
        simulation.pass(1.seconds)
        with(simulation.state) {
            assertEquals(low, tracks.currentVideo)
            assertEquals(low, tracks.selectedVideo)
            assertEquals(german, tracks.currentAudio)
            assertEquals(englishText, tracks.currentSubtitles)
            assertEquals(1.minutes..2.minutes, repeatedRange)
            assertEquals(2.seconds, subtitleDelay)
        }
    }

    // Languages

    @Test
    fun theLanguageOfTheSoundIsRemembered() = runTest {
        val simulation = playing()
        assertEquals(english, simulation.state.tracks.currentAudio)
        simulation.player.selectAudio(description)
        assertEquals(description, simulation.state.tracks.currentAudio)
        assertEquals(listOf("de"), simulation.state.preferences.audioLanguages)
        assertTrue(simulation.state.preferences.prefersAudioDescription)
        simulation.player.next()
        simulation.pass(1.seconds)
        assertEquals(description, simulation.state.tracks.currentAudio)
    }

    @Test
    fun theLanguageOfTheSubtitlesIsRemembered() = runTest {
        val simulation = playing()
        assertNull(simulation.state.tracks.currentSubtitles)
        simulation.player.selectSubtitles(germanText)
        assertEquals(germanText, simulation.state.tracks.currentSubtitles)
        assertEquals(SubtitlePreference.Always(listOf("de")), simulation.state.preferences.subtitles)
        simulation.player.next()
        simulation.pass(1.seconds)
        assertEquals(germanText, simulation.state.tracks.currentSubtitles)
        simulation.player.selectSubtitles(null)
        assertNull(simulation.state.tracks.currentSubtitles)
        assertEquals(SubtitlePreference.ForcedOnly, simulation.state.preferences.subtitles)
        simulation.pass(1.minutes)
        assertNull(simulation.state.tracks.currentSubtitles)
    }

    @Test
    fun offKeepsWhatEverybodyShouldRead() = runTest {
        val simulation = playing(Tracks(tracks.video, tracks.audio, tracks.subtitles, currentSubtitles = forced))
        simulation.player.selectSubtitles(germanText)
        simulation.settle()
        simulation.player.selectSubtitles(null)
        simulation.settle()
        assertEquals(forced, simulation.state.tracks.currentSubtitles)
    }

    @Test
    fun newLanguagesEndWhatWasChosen() = runTest {
        val simulation = playing()
        simulation.player.selectAudio(german)
        simulation.player.selectSubtitles(germanText)
        simulation.settle()
        simulation.player.updatePreferences {
            it.copy(audioLanguages = listOf("en"), subtitles = SubtitlePreference.Always(listOf("en")))
        }
        simulation.settle()
        assertEquals(english, simulation.state.tracks.currentAudio)
        assertEquals(englishText, simulation.state.tracks.currentSubtitles)
    }

    @Test
    fun otherPreferencesLeaveTheTracksAlone() = runTest {
        val simulation = playing()
        simulation.player.selectAudio(german)
        simulation.player.selectSubtitles(germanText)
        simulation.settle()
        val before = simulation.wire.said.size
        simulation.player.updatePreferences { it.copy(maxHeight = 720) }
        simulation.settle()
        assertEquals(german, simulation.state.tracks.currentAudio)
        assertEquals(germanText, simulation.state.tracks.currentSubtitles)
        assertEquals(listOf(Wire.Prefer(simulation.state.preferences, null)), simulation.wire.said.drop(before))
        // And no change is no work.
        simulation.player.updatePreferences { it }
        simulation.player.updatePreferences { it.copy(maxHeight = 720) }
        assertEquals(before + 1, simulation.wire.said.size)
    }

    /** The menu of another item is still open. */
    @Test
    fun aTrackThatTheItemDoesNotHaveIsIgnored() = runTest {
        val simulation = playing()
        val before = simulation.state
        with(simulation.player) {
            selectVideo(Track.Video("other"))
            selectAudio(Track.Audio("other", language = "fr"))
            selectSubtitles(Track.Subtitles("other", language = "fr"))
            selectSecondSubtitles(Track.Subtitles("other"))
        }
        simulation.settle()
        assertEquals(before, simulation.state)
    }

    @Test
    fun soundThatNothingDecodesCanBeSeenButNotChosen() = runTest {
        val dts = Track.Audio("dts", language = "en", mimeType = "audio/vnd.dts")
        val simulation = playing(Tracks(audio = listOf(german), unsupported = listOf(dts)))
        assertEquals(listOf(dts), simulation.state.tracks.unsupported)
        assertEquals(listOf(german), simulation.state.tracks.audio)
        assertEquals(german, simulation.state.tracks.currentAudio)
        simulation.player.selectAudio(dts)
        simulation.pass(1.seconds)
        assertEquals(german, simulation.state.tracks.currentAudio)
        assertEquals(PlaybackPreferences(), simulation.state.preferences)
    }

    @Test
    fun aFilmPlaysWithoutTheSoundThatNothingDecodes() = runTest {
        val dts = Track.Audio("dts", language = "en", mimeType = "audio/vnd.dts")
        val simulation = playing(Tracks(unsupported = listOf(dts)))
        assertEquals(PlaybackStatus.Playing, simulation.state.status)
        assertEquals(listOf(dts), simulation.state.tracks.unsupported)
        assertEquals(emptyList(), simulation.state.tracks.audio)
        assertNull(simulation.state.tracks.currentAudio)
    }

    // Numbers

    @Test
    fun aNumberOutOfRangeBecomesTheNearestOne() = runTest {
        val player = playing().player
        val state = player.state
        for ((wanted, speed) in listOf(0f to 0.25f, -1f to 0.25f, 9f to 4f, Float.POSITIVE_INFINITY to 4f)) {
            player.setSpeed(wanted)
            assertEquals(speed, state.value.speed)
        }
        for ((wanted, volume) in listOf(-1f to 0f, 2f to 1f, Float.NEGATIVE_INFINITY to 0f)) {
            player.setVolume(wanted)
            assertEquals(volume, state.value.volume)
        }
        player.setAudioDelay(9.seconds)
        assertEquals(500.milliseconds, state.value.audioDelay)
        player.setAudioDelay(-Duration.INFINITE)
        assertEquals(-500.milliseconds, state.value.audioDelay)
        player.updateAudioEffects { it.copy(pitch = 99f, equalizer = List(11) { -99f }) }
        assertEquals(AudioEffects(pitch = 12f, equalizer = List(10) { -12f }), state.value.audioEffects)
        player.setSubtitleDelay(9.minutes)
        assertEquals(1.minutes, state.value.subtitleDelay)
        player.setSubtitleDelay(-9.minutes)
        assertEquals(-1.minutes, state.value.subtitleDelay)
        player.setRepeatedRange(5.seconds..5.seconds)
        assertEquals(5.seconds..5.1.seconds, state.value.repeatedRange)
    }

    @Test
    fun whatIsNoNumberIsAMistakeOfTheApp() = runTest {
        val player = playing().player
        assertFailsWith<IllegalArgumentException> { player.setSpeed(Float.NaN) }
        assertFailsWith<IllegalArgumentException> { player.setVolume(Float.NaN) }
        assertEquals(1f, player.state.value.speed)
    }

    @Test
    fun aMutedPlayerRemembersItsVolume() = runTest {
        val simulation = playing()
        simulation.player.setVolume(0.5f)
        simulation.player.setMuted(true)
        assertEquals(0.5f, simulation.state.volume)
        simulation.player.setMuted(false)
        assertEquals(listOf(0.5, 0.0, 0.5), simulation.wire.commands<Command.SetVolume>().map { it.volume })
    }

    // Playing a part again and again

    @Test
    fun aPartRepeatsUntilNobodyWantsItAnyMore() = runTest {
        val simulation = playing()
        simulation.player.setRepeatedRange(2.seconds..5.seconds)
        simulation.pass(30.seconds)
        assertTrue(simulation.player.position() in 2.seconds..5.seconds)
        assertEquals(1, simulation.statuses().count { it == PlaybackStatus.Playing })
        simulation.player.setRepeatedRange(null)
        assertNull(simulation.state.repeatedRange)
        simulation.pass(30.seconds)
        assertTrue(simulation.player.position() > 30.seconds)
    }

    @Test
    fun aPartThatNobodyCouldCheckIsCutToTheFilm() = runTest {
        val simulation = Simulation(this) { SimulatedItem(duration = 10.seconds) }
        simulation.player.play(Media("a"))
        simulation.player.setRepeatedRange(20.seconds..30.seconds)
        assertEquals(20.seconds..30.seconds, simulation.state.repeatedRange)
        simulation.pass(100.milliseconds)
        assertEquals(9.9.seconds..10.seconds, simulation.state.repeatedRange)
        val sent = simulation.wire.commands<Command.SetRepeatedRange>()
        assertEquals(9.9.seconds..10.seconds, sent.last().range)
        simulation.pass(1.minutes)
        assertEquals(PlaybackStatus.Playing, simulation.state.status)
        assertTrue(simulation.player.position() >= 9.9.seconds)
    }

    @Test
    fun aFasterFilmEndsEarlier() = runTest {
        val simulation = playing()
        simulation.player.setSpeed(2f)
        simulation.pass(10.seconds)
        assertEquals(21.seconds, simulation.player.position())
        simulation.player.setSpeed(0.5f)
        simulation.pass(10.seconds)
        assertEquals(26.seconds, simulation.player.position())
    }

    private fun TestScope.playing(tracks: Tracks = this@SettingsTest.tracks): Simulation {
        val simulation = Simulation(this) { SimulatedItem(tracks = tracks) }
        simulation.player.play(listOf(Media("a"), Media("b")))
        simulation.pass(100.milliseconds + 1.seconds)
        return simulation
    }
}
