package com.xvpfoundation.xvp

import com.xvpfoundation.xvp.PlayerEvent.SubtitlesFailed
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest

/** Files with subtitles that a viewer brings while the film plays. */
@OptIn(InternalXvpApi::class)
class AddedSubtitlesTest {

    private val english = Track.Subtitles("en", language = "en")
    private val mine = SubtitleFile("content://files/1", label = "Mine")
    private val german = SubtitleFile("content://files/2", language = "de")

    private fun TestScope.playing(vararg media: Media = arrayOf(Media("a")), preferences: PlaybackPreferences = PlaybackPreferences()) =
        Simulation(this, preferences) { SimulatedItem(1.minutes, tracks = Tracks(subtitles = listOf(english))) }.apply {
            player.play(media.toList())
            pass(1.seconds + 100.milliseconds)
        }

    private val Simulation.opened: Int
        get() = wire.said.count { it is Wire.Open }

    private val Simulation.labels: List<String?>
        get() = state.tracks.subtitles.map { it.label ?: it.language }

    @Test
    fun aFileAppearsWhileTheFilmPlays() = runTest {
        val simulation = playing()
        val position = simulation.player.position()
        simulation.player.addSubtitles(mine)
        // Whoever looks into the queue at once finds it there.
        assertEquals(listOf(mine), simulation.state.media?.subtitles)
        simulation.settle()
        assertEquals(listOf("en", "Mine"), simulation.labels)
        assertEquals("Mine", simulation.state.tracks.currentSubtitles?.label)
        assertEquals(1, simulation.opened)
        assertEquals(position, simulation.player.position())
        simulation.player.addSubtitles(german)
        simulation.settle()
        assertEquals(listOf("en", "Mine", "de"), simulation.labels)
        assertEquals("de", simulation.state.tracks.currentSubtitles?.language)
        // As if the viewer had chosen it in a menu.
        assertEquals(SubtitlePreference.Always(listOf("de")), simulation.state.preferences.subtitles)
    }

    @Test
    fun aFileCanWaitUntilSomebodyChoosesIt() = runTest {
        val simulation = playing()
        simulation.player.addSubtitles(mine, select = false)
        simulation.settle()
        assertEquals(listOf("en", "Mine"), simulation.labels)
        assertNull(simulation.state.tracks.currentSubtitles)
        assertEquals(PlaybackPreferences(), simulation.state.preferences)
        // The same file again is no second one.
        simulation.player.addSubtitles(mine)
        assertEquals("Mine", simulation.state.tracks.currentSubtitles?.label)
        simulation.settle()
        assertEquals(listOf("en", "Mine"), simulation.labels)
        assertEquals("Mine", simulation.state.tracks.currentSubtitles?.label)
    }

    @Test
    fun aFileCanComeBeforeAnybodyKnowsTheFilm() = runTest {
        val simulation = Simulation(this) { SimulatedItem(tracks = Tracks(subtitles = listOf(english))) }
        simulation.player.play(Media("a"))
        simulation.player.addSubtitles(mine)
        simulation.pass(50.milliseconds)
        simulation.player.addSubtitles(german)
        simulation.pass(100.milliseconds)
        assertEquals(listOf("en", "Mine", "de"), simulation.labels)
        assertEquals("de", simulation.state.tracks.currentSubtitles?.language)
    }

    @Test
    fun whoeverChoosesSomethingElseInBetweenGetsThat() = runTest {
        val simulation = Simulation(this) { SimulatedItem(tracks = Tracks(subtitles = listOf(english))) }
        simulation.player.play(Media("a"))
        simulation.player.addSubtitles(mine)
        simulation.player.selectSubtitles(null)
        simulation.pass(1.seconds)
        assertEquals(listOf("en", "Mine"), simulation.labels)
        assertNull(simulation.state.tracks.currentSubtitles)
    }

    @Test
    fun theItemKeepsTheFile() = runTest {
        val simulation = playing(Media("a", title = "A"), Media("b"))
        simulation.player.addSubtitles(mine)
        simulation.settle()
        // After a rotation, or with another title, the app knows nothing of the file.
        simulation.player.open(listOf(Media("a", title = "A"), Media("b")))
        simulation.player.updateQueue { listOf(Media("a", title = "New"), Media("b")) }
        simulation.player.updateQueue { queue -> queue.items.map { it.copy(artist = "Somebody") } }
        simulation.settle()
        assertEquals(1, simulation.opened)
        assertEquals(listOf(listOf(mine), emptyList()), simulation.state.queue.items.map { it.subtitles })
        assertEquals("Mine", simulation.state.tracks.currentSubtitles?.label)
        // It is there when the item opens again.
        simulation.player.next()
        simulation.pass(1.seconds)
        assertEquals(listOf("en"), simulation.labels)
        simulation.player.skipTo(0)
        simulation.pass(1.seconds)
        assertEquals(listOf("en", "Mine"), simulation.labels)
    }

    @Test
    fun afterAFailureTheFileIsShownAgain() = runTest {
        val simulation = playing()
        simulation.player.addSubtitles(mine)
        simulation.settle()
        simulation.engine.fail(XvpException.Network())
        simulation.settle()
        simulation.player.play()
        simulation.pass(1.seconds)
        assertEquals(2, simulation.opened)
        assertEquals("Mine", simulation.state.tracks.currentSubtitles?.label)
    }

    @Test
    fun aFileThatNobodyCanReadIsAnEvent() = runTest {
        val simulation = playing()
        simulation.player.addSubtitles(mine)
        simulation.settle()
        val error = XvpException.Damaged("no words")
        simulation.engine.failSubtitles(mine, error)
        simulation.settle()
        assertEquals(SubtitlesFailed(Media("a", subtitles = listOf(mine)), mine, error), simulation.events.last())
        assertTrue(simulation.state.isPlaying)
        // The viewer sees that it is not on, and can try once more.
        assertNull(simulation.state.tracks.currentSubtitles)
        assertEquals(listOf("en", "Mine"), simulation.labels)
        simulation.player.selectSubtitles(simulation.state.tracks.subtitles.last())
        simulation.settle()
        assertEquals("Mine", simulation.state.tracks.currentSubtitles?.label)
        assertTrue(error.toString() in simulation.player.report())
    }

    @Test
    fun aFileOfTheMediaCanFailAsWell() = runTest {
        val media = Media("a", subtitles = listOf(german, mine))
        val simulation = playing(media)
        simulation.player.selectSubtitles(simulation.state.tracks.subtitles.last())
        simulation.settle()
        simulation.engine.failSubtitles(mine, XvpException.Http(404))
        simulation.settle()
        assertEquals(mine, (simulation.events.last() as SubtitlesFailed).file)
        // The viewer has no language here, so nothing else takes its place.
        assertNull(simulation.state.tracks.currentSubtitles)
    }

    @Test
    fun aFileComesDuringAnAdAndBelongsToTheFilm() = runTest {
        val simulation = playing(Media("a"), Media("b"))
        simulation.engine.showAd(Ad("break", duration = 5.seconds))
        simulation.player.addSubtitles(mine)
        simulation.settle()
        assertEquals("Mine", simulation.state.tracks.currentSubtitles?.label)
        assertEquals("break", simulation.state.ad?.id)
        simulation.engine.showAd(null)
        // The next item is ready by now, and has none of it.
        simulation.pass(50.seconds)
        assertEquals("Mine", simulation.state.tracks.currentSubtitles?.label)
        simulation.pass(10.seconds)
        assertEquals("b", simulation.state.media?.id)
        assertEquals(listOf("en"), simulation.labels)
        assertEquals(listOf(listOf(mine), emptyList()), simulation.state.queue.items.map { it.subtitles })
    }

    @Test
    fun eachFailureIsToldOnce() = runTest {
        val simulation = playing()
        simulation.player.addSubtitles(mine)
        simulation.player.addSubtitles(german, select = false)
        simulation.settle()
        val errors = listOf(XvpException.Http(500), XvpException.Damaged("no words"))
        for (error in errors) {
            simulation.engine.failSubtitles(mine, error)
            simulation.settle()
            simulation.player.selectSubtitles(simulation.state.tracks.subtitles.first { it.label == "Mine" })
            simulation.settle()
        }
        simulation.player.seekTo(30.seconds)
        simulation.pass(5.seconds)
        val media = Media("a", subtitles = listOf(mine, german))
        assertEquals(errors.map { SubtitlesFailed(media, mine, it) }, simulation.events.filterIsInstance<SubtitlesFailed>())
    }

    @Test
    fun withoutAnItemNothingHappens() = runTest {
        val simulation = Simulation(this)
        simulation.player.addSubtitles(mine)
        simulation.settle()
        assertEquals(PlayerState(), simulation.state)
        simulation.player.play(Media("a"))
        simulation.pass(1.seconds)
        assertEquals(emptyList(), simulation.labels)
    }
}
