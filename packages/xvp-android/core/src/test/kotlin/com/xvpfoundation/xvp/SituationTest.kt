package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** Every line of "Why it does not play" in the design, as far as it needs no device. */
class SituationTest {

    /** A film that plays while somebody looks at it. */
    private val film =
        Situation(
            wantsToPlay = true,
            isOpen = true,
            hasSound = true,
            hasPictures = true,
            focus = Focus.Granted,
        )

    private val song = film.copy(hasPictures = false)

    private fun Situation.with(otherAudio: OtherAudio) = copy(audio = AudioOptions(otherAudio = otherAudio))

    private fun assertHeld(reason: PauseReason, situation: Situation) {
        assertEquals(reason, situation.hold)
        assertFalse(situation.plays(isPlaying = true))
    }

    private fun assertPlays(situation: Situation) {
        assertNull(situation.hold)
        assertTrue(situation.plays(isPlaying = false))
    }

    @Test
    fun aFilmPlays() = assertPlays(film)

    @Test
    fun nobodyHoldsWhatNobodyWants() {
        val paused = film.copy(wantsToPlay = false, isSeen = false, focus = Focus.Held)
        assertNull(paused.hold)
        assertFalse(paused.plays(isPlaying = true))
    }

    @Test
    fun aCallHoldsIt() = assertHeld(PauseReason.OtherApp, film.copy(focus = Focus.Held))

    @Test
    fun aCallThatCoversTheAppIsStillACall() =
        assertHeld(PauseReason.OtherApp, film.copy(focus = Focus.Held, isSeen = false))

    @Test
    fun aMutedFilmDoesNotCareAboutACall() = assertPlays(film.copy(focus = Focus.Held, volume = 0.0))

    @Test
    fun theHomeScreenHoldsFilmsAndMusic() {
        assertHeld(PauseReason.Background, film.copy(isSeen = false))
        assertHeld(PauseReason.Background, song.copy(isSeen = false))
    }

    @Test
    fun aSessionPlaysOnInTheBackground() {
        val background = film.copy(isSeen = false, hasLostSurface = true, playsInBackground = true)
        assertPlays(background)
        assertPlays(background.copy(hasPictures = false))
    }

    @Test
    fun aTelevisionStopsAVideoAllTheSame() {
        val background = film.copy(isSeen = false, playsInBackground = true, isTelevision = true)
        assertHeld(PauseReason.Background, background)
        assertPlays(background.copy(hasPictures = false))
    }

    @Test
    fun aVideoWithoutItsPlaceWaitsForAnother() {
        assertHeld(PauseReason.Background, film.copy(hasLostSurface = true))
        assertPlays(song.copy(hasLostSurface = true))
    }

    // Who has the sound.

    @Test
    fun itAsksAsSoonAsTheMediaHasSound() {
        val loading = film.copy(hasSound = null, hasPictures = null, focus = Focus.None)
        assertFalse(loading.asksForFocus)
        assertFalse(loading.plays(isPlaying = false))
        assertTrue(loading.copy(hasSound = true).asksForFocus)
        assertFalse(loading.copy(hasSound = true).plays(isPlaying = false))
    }

    @Test
    fun whatNobodyHearsAsksNobody() {
        val open = film.copy(focus = Focus.None)
        for (silent in listOf(open.copy(hasSound = false), open.copy(volume = 0.0), open.with(OtherAudio.GoesOn))) {
            assertFalse(silent.asksForFocus)
            assertPlays(silent)
        }
    }

    @Test
    fun nobodyAsksBeforeTheViewerWantsToPlayOrFromTheBackground() {
        assertFalse(film.copy(focus = Focus.None, wantsToPlay = false).asksForFocus)
        assertFalse(film.copy(focus = Focus.None, isSeen = false).asksForFocus)
        assertFalse(film.copy(focus = Focus.None, isOpen = false).asksForFocus)
        assertFalse(film.copy(focus = Focus.Asked).asksForFocus)
    }

    @Test
    fun theNextItemStartsAtOnceWithTheSoundOfTheLast() {
        assertPlays(film.copy(hasSound = null, hasPictures = null))
    }

    @Test
    fun soundThatComesBackDoesNotStopThePictures() {
        val asked = film.copy(focus = Focus.Asked)
        assertTrue(asked.plays(isPlaying = true))
        assertFalse(asked.plays(isPlaying = false))
    }

    @Test
    fun aFilmKeepsTheSoundInAPause() {
        assertFalse(film.copy(wantsToPlay = false).givesFocusBack)
        assertFalse(film.copy(isSeen = false).givesFocusBack)
    }

    @Test
    fun aVoiceMessageGivesItBackAtOnce() {
        for (other in listOf(OtherAudio.Pauses, OtherAudio.GetsQuieter)) {
            val message = song.with(other)
            assertFalse(message.givesFocusBack)
            assertTrue(message.copy(wantsToPlay = false).givesFocusBack)
            assertTrue(message.copy(isSeen = false).givesFocusBack)
        }
    }

    @Test
    fun nobodyKeepsTheSoundForNothing() {
        assertTrue(film.copy(isOpen = false).givesFocusBack)
        assertTrue(film.copy(volume = 0.0).givesFocusBack)
        assertTrue(film.copy(hasSound = false).givesFocusBack)
        assertFalse(film.copy(isOpen = false, focus = Focus.None).givesFocusBack)
    }

    @Test
    fun nobodyWaitsForTheEndOfACallAfterAPause() {
        assertFalse(film.copy(focus = Focus.Held).givesFocusBack)
        assertTrue(film.copy(focus = Focus.Held, wantsToPlay = false).givesFocusBack)
        assertTrue(film.copy(focus = Focus.Asked, wantsToPlay = false).givesFocusBack)
    }

    @Test
    fun headphonesMatterWhileThereIsSomethingToHear() {
        assertTrue(film.isHeard(isPlaying = true))
        assertFalse(film.isHeard(isPlaying = false))
        assertFalse(film.copy(volume = 0.0).isHeard(isPlaying = true))
        assertFalse(film.copy(hasSound = false).isHeard(isPlaying = true))
    }
}
