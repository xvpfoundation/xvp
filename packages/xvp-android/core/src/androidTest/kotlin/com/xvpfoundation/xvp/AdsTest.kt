package com.xvpfoundation.xvp

import android.graphics.Color
import android.media.AudioManager
import android.util.Log
import android.view.SurfaceHolder
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.xvpfoundation.xvp.PlayerEvent.AdFinished
import com.xvpfoundation.xvp.PlayerEvent.AdStarted
import com.xvpfoundation.xvp.PlayerEvent.Finished
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.measureTime
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import mockwebserver3.MockResponse
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** The breaks that a stream announces, with the player of the API: what an app hears, and what a viewer sees. */
@RunWith(AndroidJUnit4::class)
class AdsTest {

    private val stage = StageRule()

    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(stage)

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val server = MediaServer()
    private val events = CopyOnWriteArrayList<PlayerEvent>()
    private val places = Places()
    private val player = XvpPlayer(instrumentation.targetContext, resumeStore = places, onEvent = events::add)
    private val output = player.addOutput()
    private val other = OtherSound()

    /** Remembers what the player has said about the place of the viewer. */
    private class Places : ResumeStore {
        val all = CopyOnWriteArrayList<Duration?>()

        override suspend fun load(mediaId: String): Duration? = null

        override suspend fun save(mediaId: String, position: Duration?, duration: Duration?) {
            all += position
        }
    }

    @BeforeTest
    fun show(): Unit = instrumentation.runOnMainSync {
        fun show(holder: SurfaceHolder) {
            val frame = holder.surfaceFrame
            output.setSurface(holder.surface, frame.width(), frame.height())
        }
        stage.activity.onSurface = { if (it == null) output.clearSurface() else show(it) }
        stage.activity.view.holder.takeIf { it.surface?.isValid == true }?.let(::show)
    }

    @AfterTest
    fun close(): Unit = runBlocking {
        other.stop()
        player.close()
        player.awaitClosed()
        server.close()
    }

    /** Plays the stream of 12 seconds with these breaks, which all of its qualities announce. */
    private fun play(vararg breaks: String, start: Duration? = null) {
        val lines = breaks.joinToString("") { "#EXT-X-DATERANGE:CLASS=\"com.apple.hls.interstitial\",$it\n" }
        val dates = "#EXT-X-PROGRAM-DATE-TIME:2026-12-24T04:00:00Z\n$lines"
        server.trouble = { request ->
            val name = request.name.takeIf { it == "low.m3u8" || it == "high.m3u8" }
            name?.let {
                val list = instrumentation.context.assets.open("stream/$it").use { file -> file.readBytes().decodeToString() }
                MockResponse.Builder()
                    .addHeader("Content-Type", "application/vnd.apple.mpegurl")
                    .body(list.replace("#EXT-X-MAP", "$dates#EXT-X-MAP"))
                    .build()
            }
        }
        player.play(Media(server.at("stream/master.m3u8"), start = start))
    }

    /** A break at a second of the stream, with a film of colored bars that takes four seconds. */
    private fun pause(name: String, at: Int, rest: String = "", film: String = "Tracks.mkv"): String {
        val date = "2026-12-24T04:00:${"%02d".format(at)}Z"
        return "ID=\"$name\",START-DATE=\"$date\",X-ASSET-URI=\"${server.at(film)}\",X-RESUME-OFFSET=0$rest"
    }

    private suspend fun await(what: String, patience: Duration = 10.seconds, isSo: PlayerState.() -> Boolean) {
        val state = withTimeoutOrNull(patience) { player.state.first { it.isSo() } }
        checkNotNull(state) { "Not $what within $patience, but ${player.state.value} and $events" }
    }

    private suspend fun awaitAd(name: String) = await("the ad $name") { ad?.id == name && status == PlaybackStatus.Playing }

    private suspend fun awaitFilm() = await("the film") { ad == null && status == PlaybackStatus.Playing }

    private suspend fun awaitPosition(at: Duration) {
        val isThere = withTimeoutOrNull(10.seconds) { while (player.position() < at) delay(5.milliseconds) }
        checkNotNull(isThere) { "Not at $at, but at ${player.position()}: ${player.state.value}" }
    }

    /** Waits until the display shows the blue bar of the ad, or the film, which has something light there. */
    private suspend fun awaitSight(ofAd: Boolean) {
        val isThere =
            withTimeoutOrNull(3.seconds) {
                do {
                    val color = stage.activity.look().getPixel(18, 14)
                } while ((Color.blue(color) > 150 && Color.red(color) < 100) != ofAd)
            }
        checkNotNull(isThere) { "The display does not show the ${if (ofAd) "ad" else "film"}" }
    }

    /** How long it takes until so much of the ad has played. */
    private suspend fun awaitAdPosition(at: Duration): Duration = measureTime {
        val isThere =
            withTimeoutOrNull(10.seconds) {
                while ((player.progress().adPosition ?: Duration.ZERO) < at) delay(5.milliseconds)
            }
        checkNotNull(isThere) { "The ad is not at $at, but at ${player.progress().adPosition}" }
    }

    private fun assertNear(expected: Duration, position: Duration) =
        assertTrue((position - expected).absoluteValue < 60.milliseconds, "$position, not $expected")

    @Test
    fun adsPlayBeforeAFilmInItsMiddleAndAfterIt(): Unit = runBlocking {
        play(
            pause("a", at = 0, ",CUE=\"PRE\""),
            pause("b", at = 6),
            pause("c", at = 12, ",CUE=\"POST\",X-PLAYOUT-LIMIT=1.5"),
        )
        awaitAd("a")
        awaitSight(ofAd = true)
        val _ = awaitAdPosition(200.milliseconds)
        // Everything but the ad itself means the film.
        val progress = player.progress()
        assertEquals(Duration.ZERO, progress.position)
        assertEquals(Duration.ZERO..12.seconds, progress.range)
        assertNear(4.02.seconds, checkNotNull(player.state.value.ad?.duration))
        awaitFilm()
        assertNull(player.progress().adPosition)
        assertTrue(player.position() < 60.milliseconds)
        awaitSight(ofAd = false)

        player.seekTo(4.5.seconds)
        awaitAd("b")
        val change = awaitAdPosition(50.milliseconds)
        awaitSight(ofAd = true)
        assertNear(6.seconds, player.position())
        val rest = 4.02.seconds - checkNotNull(player.progress().adPosition)
        val left = measureTime { awaitFilm() }
        assertNear(6.seconds, player.position())
        val back = measureTime { awaitPosition(6.1.seconds) }
        Log.i("XVPTest", "The ad runs after $change, ends ${left - rest} late, and the film runs after $back")
        assertTrue(maxOf(change, left - rest, back) < 1.seconds) // an emulator can have a lot to do
        awaitSight(ofAd = false)

        player.seekTo(10.5.seconds)
        awaitAd("c")
        awaitSight(ofAd = true)
        await("the end") { status == PlaybackStatus.Ended }
        assertNull(player.state.value.ad)
        assertNear(12.seconds, player.position())
        awaitSight(ofAd = false)
        val told = events.filter { it is AdStarted || it is AdFinished || it is Finished }
        assertEquals(listOf("a", "a", "b", "b", "c", "c", "end"), told.map { it.name })
        assertEquals(0, player.statistics().stallCount)
    }

    @Test
    fun aViewerLeavesTheAppInAnAdAndSkipsItLater(): Unit = runBlocking {
        play(pause("a", at = 5), start = 4.seconds)
        awaitAd("a")
        stage.leave()
        await("the way home") { status != PlaybackStatus.Playing }
        val before = checkNotNull(player.progress().adPosition)
        delay(1.seconds)
        stage.comeBack()
        awaitAd("a")
        val after = checkNotNull(player.progress().adPosition)
        assertTrue(after in (before - 60.milliseconds)..(before + 500.milliseconds), "$before, then $after")
        awaitSight(ofAd = true)
        player.pause()
        await("a pause") { status is PlaybackStatus.Paused }
        awaitSight(ofAd = true)
        assertEquals("a", player.state.value.ad?.id)
        player.skipAd()
        await("the film") { ad == null }
        assertNear(5.seconds, player.position())
        player.play()
        awaitPosition(5.5.seconds)
        awaitSight(ofAd = false)
        assertTrue(events.filterIsInstance<AdFinished>().single().wasSkipped)
    }

    @Test
    fun anAdStopsWhenTheSoundIsTaken(): Unit = runBlocking {
        play(pause("a", at = 5), start = 4.seconds)
        awaitAd("a")
        other.start(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        await("held") { status == PlaybackStatus.Interrupted(PauseReason.OtherApp) }
        assertAdStands()
        other.stop()
        awaitAd("a")
        other.start(AudioManager.AUDIOFOCUS_GAIN)
        await("stopped") { status == PlaybackStatus.Paused(PauseReason.OtherApp) }
        assertAdStands()
        player.play()
        awaitAd("a")
        delay(200.milliseconds) // it listens only while there is something to hear
        rootShell("am broadcast --receiver-foreground -a ${AudioManager.ACTION_AUDIO_BECOMING_NOISY}")
        await("without headphones") { status == PlaybackStatus.Paused(PauseReason.Disconnected) }
        assertAdStands()
        player.play()
        awaitFilm()
        awaitPosition(5.3.seconds)
        assertEquals(listOf(false), events.filterIsInstance<AdFinished>().map { it.wasSkipped })
        assertEquals(1, events.count { it is AdStarted })
    }

    private suspend fun assertAdStands() {
        delay(500.milliseconds) // the sound that is on its way still counts
        val before = checkNotNull(player.progress().adPosition)
        delay(300.milliseconds)
        assertEquals(before, player.progress().adPosition)
        assertEquals("a", player.state.value.ad?.id)
    }

    @Test
    fun whoeverLeavesDuringTheLastAdHasSeenTheFilm(): Unit = runBlocking {
        play(pause("c", at = 12, ",CUE=\"POST\""), start = 10.5.seconds)
        awaitAd("c")
        delay(500.milliseconds)
        Log.i("XVPTest", "In the last ad the film is at ${player.position()} of ${player.state.value.duration}")
        player.pause()
        await("a pause") { status is PlaybackStatus.Paused }
        player.stop()
        delay(500.milliseconds)
        // Otherwise the next time would begin with the last picture.
        assertNull(places.all.last(), "${places.all}")
    }

    @Test
    fun subtitlesThatComeInAnAdBelongToTheFilm(): Unit = runBlocking {
        val words = File(instrumentation.targetContext.cacheDir, "ad.srt")
        words.writeText("1\n00:00:00,000 --> 00:01:00,000\nHallo\n")
        play(pause("a", at = 5, ",X-PLAYOUT-LIMIT=2"), start = 4.seconds)
        awaitAd("a")
        player.addSubtitles(SubtitleFile(words.path, label = "Mine"))
        await("chosen") { tracks.currentSubtitles?.label == "Mine" }
        assertEquals("a", player.state.value.ad?.id)
        assertTrue(player.cues.value.isEmpty())
        awaitFilm()
        val cues = withTimeoutOrNull(3.seconds) { player.cues.first { it.isNotEmpty() } }
        assertEquals("Hallo", cues?.single()?.text)
        assertTrue(events.none { it is PlayerEvent.SubtitlesFailed })
    }

    @Test
    fun aFilmGoesOnWithoutAnAdThatNobodyCanLoad(): Unit = runBlocking {
        play(pause("a", at = 5, film = "nothing.mp4"), pause("b", at = 7, film = "Styled.ass"), start = 4.seconds)
        awaitFilm()
        val time = measureTime { awaitPosition(8.5.seconds) }
        assertTrue(time < 7.seconds, "$time")
        assertNull(player.state.value.ad)
        assertTrue(events.none { it is AdStarted || it is Finished })
        assertEquals(1, server.count("nothing.mp4"))
    }

    private val PlayerEvent.name: String
        get() =
            when (this) {
                is AdStarted -> ad.id
                is AdFinished -> ad.id
                else -> "end"
            }
}
