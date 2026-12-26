package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.ImageFormat
import android.graphics.SurfaceTexture
import android.media.AudioManager
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.view.Surface
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicReference
import kotlin.random.Random
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.ZERO
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.measureTime
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** The player as apps use it: all calls come from the main thread, and there is a real screen. */
@RunWith(AndroidJUnit4::class)
class PlayerTest {

    private val stage = StageRule()

    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(stage)

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val server = MediaServer()
    private val other = OtherSound()
    private val events = CopyOnWriteArrayList<PlayerEvent>()
    private val player = onMain("XvpPlayer") { XvpPlayer(context, onEvent = { events += it }) }
    private val stream = Media(server.at("stream/master.m3u8"))

    @AfterTest
    fun close(): Unit = runBlocking {
        other.stop()
        onMain("close") { player.close() }
        withTimeout(10.seconds) { player.awaitClosed() }
        server.close()
    }

    /** Does it where apps do it, and says how long they would wait. */
    private fun <T : Any> onMain(what: String, act: () -> T): T {
        lateinit var result: T
        instrumentation.runOnMainSync {
            val time = measureTime { result = act() }
            if (time > 5.milliseconds) Log.i("XVPTest", "The main thread waits $time for $what")
        }
        return result
    }

    @IgnorableReturnValue
    private suspend fun await(what: String, patience: Duration = 15.seconds, isSo: PlayerState.() -> Boolean): PlayerState =
        try {
            withTimeout(patience) { player.state.first { it.isSo() } }
        } catch (_: TimeoutCancellationException) {
            throw AssertionError("Not $what within $patience, but at ${player.position()}: ${player.state.value}")
        }

    private suspend fun awaitReady() {
        val isReady = withTimeoutOrNull(15.seconds) { player.awaitReady() }
        assertEquals(true, isReady, "at ${player.position()}: ${player.state.value}")
    }

    private suspend fun awaitPosition(at: Duration, patience: Duration = 10.seconds) {
        val isThere = withTimeoutOrNull(patience) { while (player.position() < at) delay(10.milliseconds) }
        assertNotNull(isThere, "Not at $at within $patience, but at ${player.position()}: ${player.state.value}")
    }

    /** Playback goes on for a while. */
    private suspend fun assertGoesOn() {
        await("playing") { isPlaying }
        awaitPosition(player.position() + 700.milliseconds, patience = 4.seconds)
        assertTrue(player.state.value.isPlaying, "${player.state.value}")
    }

    private fun assertShowsPictures(what: String) {
        val picture = stage.activity.lookFor(32, 18) { it.light > 20 }
        assertTrue(picture.light > 20, "$what is dark: ${picture.light}")
    }

    @Test
    fun mediaFromEverywherePlays(): Unit = runBlocking {
        val output = stage.show(player)
        val file = File(context.cacheDir, "Clip.mp4")
        instrumentation.context.assets.open("Clip.mp4").use { from -> file.outputStream().use { from.copyTo(it) } }
        val addresses =
            listOf(
                "file:///android_asset/Clip.mp4",
                "android.resource://${context.packageName}/raw/small",
                file.path,
                "${ClipProvider.ADDRESS}/file",
                "${ClipProvider.ADDRESS}/pipe",
                server.at("Clip.mp4"),
                server.at("stream/master.m3u8"),
                server.at("stream/manifest.mpd"),
            )
        for (address in addresses) {
            val time = measureTime {
                onMain("play") { player.play(Media(address)) }
                awaitReady()
            }
            Log.i("XVPTest", "${address.substringAfterLast('/')} is ready after $time")
            assertGoesOn()
            assertShowsPictures(address)
            assertTrue(output.hasPicture.value, address)
            assertNotNull(player.state.value.videoSize, address)
        }
    }

    @Test
    fun aSeekGoesToItsPlace(): Unit = runBlocking {
        val _ = stage.show(player)
        onMain("open") { player.open(stream) }
        awaitReady()
        assertIs<PlaybackStatus.Paused>(player.state.value.status)
        for (place in listOf(9.seconds, 3.seconds, 11.9.seconds, ZERO)) {
            val time = measureTime {
                onMain("seekTo") { player.seekTo(place) }
                assertEquals(place, player.position()) // at once, so that a bar does not jump
                awaitReady()
            }
            Log.i("XVPTest", "At $place after $time")
            assertEquals(place, player.position())
        }
        // A finger on a bar. Only the last place counts.
        repeat(40) {
            onMain("seekTo") { player.seekTo((it * 250).milliseconds) }
            delay(12.milliseconds)
        }
        awaitReady()
        assertEquals(9.75.seconds, player.position())
        repeat(3) { onMain("seekBy") { player.seekBy((-2).seconds) } }
        awaitReady()
        assertEquals(3.75.seconds, player.position())
        onMain("play") { player.play() }
        assertGoesOn()
        onMain("seekTo") { player.seekTo(8.seconds) }
        assertGoesOn()
        assertTrue(player.position() in 8.seconds..10.seconds, "${player.position()}")
        // What is behind the end is the end, and what is before the start is the start.
        onMain("seekTo") { player.seekTo(100.seconds) }
        await("over") { status == PlaybackStatus.Ended }
        onMain("seekTo") { player.seekTo((-5).seconds) }
        assertGoesOn()
        assertTrue(player.position() < 2.seconds, "${player.position()}")
    }

    @Test
    fun aSeekToTheEndWhilePausedIsReady(): Unit = runBlocking {
        val _ = stage.show(player)
        onMain("open") { player.open(stream) }
        awaitReady()
        onMain("seekTo") { player.seekTo(12.seconds) }
        awaitReady()
        assertEquals(12.seconds, player.position())
    }

    @Test
    fun theViewerChangesLanguageQualityAndSpeed(): Unit = runBlocking {
        val _ = stage.show(player)
        for (name in listOf("master.m3u8", "manifest.mpd")) {
            onMain("play") { player.play(Media(server.at("stream/$name"))) }
            awaitReady()
            val tracks = await("offered") { tracks.audio.size == 2 && tracks.video.size == 2 }.tracks
            assertEquals(listOf(180, 90), tracks.video.map { it.size?.height }, name)
            val german = tracks.audio.first { it.language == "de" }
            onMain("selectAudio") { player.selectAudio(german) }
            val now = await("German") { this.tracks.currentAudio?.id == german.id }
            assertEquals("de", now.preferences.audioLanguages.first())
            for (quality in tracks.video.reversed()) {
                onMain("selectVideo") { player.selectVideo(quality) }
                await("in ${quality.size}") { this.tracks.currentVideo?.id == quality.id }
            }
            onMain("selectVideo") { player.selectVideo(null) }
            onMain("setSpeed") { player.setSpeed(2f) }
            assertGoesOn()
            val from = player.position()
            delay(1.seconds)
            assertTrue(player.position() - from in 1.5.seconds..2.6.seconds, "$name: ${player.position() - from}")
            onMain("setSpeed") { player.setSpeed(1f) }
            val words = player.state.value.tracks.subtitles.single()
            onMain("selectSubtitles") { player.selectSubtitles(words) }
            onMain("seekTo") { player.seekTo(4.seconds) }
            // The words of the place before can still be there.
            withTimeout(10.seconds) { val _ = player.cues.first { it.singleOrNull()?.text == "They sleep, and\nthey dream" } }
            onMain("selectSubtitles") { player.selectSubtitles(null) }
            withTimeout(5.seconds) { val _ = player.cues.first { it.isEmpty() } }
            assertGoesOn()
        }
    }

    @Test
    fun aFilmSaysWhatIsInIt(): Unit = runBlocking {
        val _ = stage.show(player)
        val words = File(context.cacheDir, "words.srt").apply { writeText("1\n00:00:00,000 --> 00:00:03,000\nHallo\n") }
        val media = Media("file:///android_asset/Tracks.mkv", subtitles = listOf(SubtitleFile(words.path, "de")))
        onMain("play") { player.play(media) }
        awaitReady()
        val state = await("offered") { tracks.subtitles.size == 2 && chapters.isNotEmpty() }
        assertEquals(listOf("en", "fr"), state.tracks.audio.map { it.language })
        assertEquals(listOf("en", "de"), state.tracks.subtitles.map { it.language })
        assertEquals(listOf("Opening", "Closing"), state.chapters.map { it.title })
        onMain("selectSubtitles") { player.selectSubtitles(state.tracks.subtitles[1]) }
        assertEquals("Hallo", withTimeout(5.seconds) { player.cues.first { it.isNotEmpty() } }.single().text)
        onMain("selectAudio") { player.selectAudio(state.tracks.audio[1]) }
        await("French") { tracks.currentAudio?.language == "fr" }
        assertGoesOn()
    }

    @Test
    fun theViewerBringsSubtitlesWhileItPlays(): Unit = runBlocking {
        val _ = stage.show(player)
        onMain("play") { player.play(stream) }
        assertGoesOn()
        val words = File(context.cacheDir, "mine.srt").apply { writeText("1\n00:00:00,000 --> 00:00:12,000\nHallo\n") }
        val mine = SubtitleFile(words.path, label = "Mine")
        onMain("addSubtitles") { player.addSubtitles(mine) }
        await("chosen") { tracks.currentSubtitles?.label == "Mine" }
        assertEquals("Hallo", withTimeout(5.seconds) { player.cues.first { it.isNotEmpty() } }.single().text)
        assertGoesOn()
        assertEquals(1, events.count { it is PlayerEvent.Started }) // the film was not opened again
        assertEquals(listOf(mine), player.state.value.media?.subtitles)
        // Nobody can read these, and the film goes on without them.
        val noWords = File(context.cacheDir, "nothing.srt").apply { writeText("These are only words.") }
        val useless = listOf(server.at("missing.srt"), "/missing.srt", noWords.path).map { SubtitleFile(it, label = it) }
        for (file in useless) onMain("addSubtitles") { player.addSubtitles(file) }
        val offered = await("offered") { useless.all { file -> tracks.subtitles.any { it.label == file.label } } }
        // The stream has a language of its own as well.
        for (file in useless + mine) assertEquals(1, offered.tracks.subtitles.count { it.label == file.label }, file.label)
        for (file in useless) {
            onMain("selectSubtitles") {
                player.selectSubtitles(player.state.value.tracks.subtitles.first { it.label == file.label })
            }
            val failure =
                withTimeout(5.seconds) {
                    var event: PlayerEvent.SubtitlesFailed? = null
                    while (event == null) {
                        event = events.filterIsInstance<PlayerEvent.SubtitlesFailed>().firstOrNull { it.file == file }
                        delay(10.milliseconds)
                    }
                    event
                }
            Log.i("XVPTest", "${file.label?.substringAfterLast('/')}: ${failure.error}")
        }
        val errors = useless.map { file -> events.last { it is PlayerEvent.SubtitlesFailed && it.file == file } }
        assertIs<XvpException.Http>((errors[0] as PlayerEvent.SubtitlesFailed).error)
        assertIs<XvpException.Storage>((errors[1] as PlayerEvent.SubtitlesFailed).error)
        assertIs<XvpException.Damaged>((errors[2] as PlayerEvent.SubtitlesFailed).error)
        assertGoesOn()
        assertNull(player.state.value.error)
    }

    @Test
    fun theStatisticsTellTheTruth(): Unit = runBlocking {
        val _ = stage.show(player)
        val localTime = measureTime {
            onMain("play") { player.play(Media("file:///android_asset/Clip.mp4")) }
            await("over") { status == PlaybackStatus.Ended }
        }
        val local = onMain("statistics") { player.statistics() }
        Log.i("XVPTest", "From this device: $local")
        assertEquals("Clip", player.state.value.metadata.title)
        assertEquals(0, local.receivedBytes)
        assertNull(local.bandwidth)
        assertTrue(local.isTrue(localTime), "$local in $localTime")
        assertTrue(local.shownPictures in 60..125, "$local")

        val remoteTime = measureTime {
            onMain("play") { player.play(Media(server.at("Clip.mp4"))) }
            await("over") { status == PlaybackStatus.Ended && media?.uri == server.at("Clip.mp4") }
        }
        val remote = onMain("statistics") { player.statistics() }
        Log.i("XVPTest", "From a server: $remote")
        assertNull(player.state.value.metadata.title)
        assertTrue(remote.receivedBytes > 10_000, "$remote")
        assertNotNull(remote.bandwidth, "$remote")
        assertTrue(remote.isTrue(remoteTime), "$remote in $remoteTime")

        // Somebody looks at something else for some seconds. No picture is missed.
        onMain("play") { player.play(stream) }
        assertGoesOn()
        val before = onMain("statistics") { player.statistics() }.droppedPictures
        stage.leave()
        delay(3.seconds)
        stage.comeBack()
        assertGoesOn()
        val after = onMain("statistics") { player.statistics() }
        Log.i("XVPTest", "Dropped $before, then ${after.droppedPictures}: $after")
        assertTrue(after.droppedPictures - before < 15, "$before, $after")
    }

    /**
     * Whether it fits a clip of four seconds that took [time] from the wish to its end. The sound of an emulator can be
     * slower than its clock, so the clip can take longer. But what comes before the first picture or sound is not played.
     */
    private fun PlaybackStatistics.isTrue(time: Duration): Boolean =
        startDelay != null && startDelay > ZERO && played > 3.7.seconds && startDelay + played < time + 50.milliseconds

    @Test
    fun aListPlaysToItsEndAndStartsOver(): Unit = runBlocking {
        val _ = stage.show(player)
        val list =
            listOf(
                Media("file:///android_asset/Clip.mp4", clip = ZERO..1.seconds),
                Media(server.at("Clip.mp4"), clip = 1.seconds..2.seconds),
                Media(server.at("stream/master.m3u8"), clip = 4.seconds..5.seconds),
                Media("android.resource://${context.packageName}/raw/song", clip = ZERO..1.seconds),
            )
        val time = measureTime {
            onMain("play") { player.play(list) }
            await("over") { status == PlaybackStatus.Ended }
        }
        Log.i("XVPTest", "Four seconds took $time")
        assertEquals(3, player.state.value.queue.index)
        assertEquals(list.map { it.id }, events.filterIsInstance<PlayerEvent.Started>().map { it.media.id })
        // The state is there first, and the event a moment later.
        fun ends() = events.filterIsInstance<PlayerEvent.Finished>().map { it.media.id to it.reason }
        val _ = withTimeoutOrNull(2.seconds) { while (ends().size < list.size) delay(5.milliseconds) }
        assertEquals(list.map { it.id to FinishReason.Ended }, ends())
        onMain("play") { player.play() }
        await("from the start") { queue.index == 0 && isPlaying }
        onMain("next") { player.next() }
        await("the second") { queue.index == 1 && isPlaying }
        onMain("previous") { player.previous() }
        await("the first") { queue.index == 0 && isPlaying }
    }

    @Test
    fun placesComeAndGoAtAnyMoment(): Unit = runBlocking {
        val random = Random(11)
        val output = stage.show(player)
        val texture = SurfaceTexture(false).apply { setDefaultBufferSize(320, 180) }
        val spare = Surface(texture)
        val second = onMain("addOutput") { player.addOutput() }
        onMain("play") { player.play(stream) }
        val holder = stage.activity.view.holder
        repeat(50) { round ->
            when (random.nextInt(8)) {
                0 -> onMain("seekTo") { player.seekTo(random.nextInt(9).seconds) }
                1 -> onMain("play") { player.play(Media("file:///android_asset/Clip.mp4", id = "$round")) }
                2 -> onMain("play") { player.play(stream) }
                3 -> onMain("togglePlay") { player.togglePlay() }
                4 -> onMain("setSurface") { second.setSurface(spare, 320, 180) }
                5 -> onMain("clearSurface") { second.clearSurface() }
                6 -> onMain("clearSurface") { output.clearSurface() }
                else -> onMain("setSurface") { output.setSurface(holder.surface, 320, 180) }
            }
            delay(random.nextLong(100).milliseconds)
        }
        onMain("setSurface") { output.setSurface(holder.surface, 320, 180) }
        onMain("close") { second.close() }
        spare.release()
        texture.release()
        onMain("play") { player.play(stream) }
        onMain("seekTo") { player.seekTo(2.seconds) }
        awaitReady()
        assertGoesOn()
        assertShowsPictures("the stream")
        assertTrue(output.hasPicture.value)
        assertNull(player.state.value.error)
    }

    /** Every part of an app can call the player, on any thread, and close it while others still do. */
    @Test
    fun anybodyMayCallFromAnywhere(): Unit = runBlocking {
        val random = Random(17)
        val films = listOf(stream, Media("file:///android_asset/Clip.mp4"), Media(server.at("nothing.mp4")))
        repeat(12) { round ->
            val itself = AtomicReference<XvpPlayer>()
            // Whoever hears of something can want something else at once.
            val second =
                XvpPlayer(
                    context,
                    onEvent = {
                        if (it is PlayerEvent.Finished) synchronized(itself) { itself.get()?.act(random.nextInt(), films) }
                    },
                )
            itself.set(second)
            second.setMuted(true)
            val listener = launch(Dispatchers.Default) {
                second.state.collect { if (it.error != null) second.play(films) }
            }
            val callers = List(6) {
                launch(Dispatchers.Default) {
                    repeat(60) {
                        second.act(random.nextInt(), films)
                        if (random.nextInt(4) == 0) delay(random.nextLong(20).milliseconds)
                    }
                }
            }
            if (round % 2 == 0) {
                callers.joinAll()
                listener.cancelAndJoin()
                synchronized(itself) { itself.set(null) } // nobody else wants anything from now on
                second.play(stream)
                second.seekTo(2.seconds)
                val isThere = withTimeoutOrNull(15.seconds) {
                    second.state.first { it.isPlaying && !it.isSeeking && it.media?.id == stream.id }
                }
                assertNotNull(isThere, "Round $round: ${second.state.value}")
            } else {
                delay(random.nextLong(200).milliseconds)
            }
            second.close()
            withTimeout(10.seconds) { second.awaitClosed() }
            assertEquals(PlayerState(), second.state.value)
            callers.joinAll()
            listener.cancel()
        }
    }

    private fun XvpPlayer.act(number: Int, films: List<Media>) {
        when (number.mod(14)) {
            0 -> play(films)
            1 -> open(films[number.mod(films.size)])
            2 -> play()
            3 -> pause()
            4 -> next()
            5 -> previous()
            6 -> stop()
            7 -> setSpeed(1 + number.mod(3) * 0.5f)
            8 -> updateQueue { it.items.reversed() }
            9 -> addSubtitles(SubtitleFile("/nothing.srt"))
            10 -> stepForward()
            11 -> { val _ = progress(); val _ = statistics(); val _ = report() }
            else -> seekTo(number.mod(12_000).milliseconds)
        }
    }

    /** From the last picture of one to the first of the next, by the times for which the decoder gives them to the display. */
    @Test
    fun theNextItemBeginsWithoutAGap(): Unit = runBlocking {
        val times = CopyOnWriteArrayList<Long>()
        val display = HandlerThread("display").apply { start() }
        ImageReader.newInstance(320, 180, ImageFormat.PRIVATE, 3).use { reader ->
            reader.setOnImageAvailableListener(
                { it.acquireNextImage().use { picture -> times += picture.timestamp } },
                Handler(display.looper),
            )
            val output = player.addOutput()
            onMain("setSurface") { output.setSurface(reader.surface, 320, 180) }
            val clip = Media(server.at("Clip.mp4"))
            onMain("play") { player.play(listOf(clip, clip.copy(id = "again"), stream)) }
            // The decoder goes on with the same format. For the stream another one has to open, which takes a while on a
            // computer that is busy.
            for ((index, most) in listOf(1 to 60.milliseconds, 2 to 250.milliseconds)) {
                awaitPosition(3.5.seconds)
                val first = times.size
                await("item $index") { queue.index == index }
                awaitPosition(0.5.seconds)
                // A pause of the first item would hide one between the two.
                val gaps = times.drop(first).zipWithNext { before, next -> (next - before).nanoseconds }
                Log.i("XVPTest", "Item $index begins after ${gaps.max()}: ${gaps.map { it.inWholeMilliseconds }}")
                assertTrue(gaps.size > 15, "$gaps")
                assertTrue(gaps.max() < most, "$gaps")
            }
            onMain("close") { output.close() }
        }
        display.quitSafely()
    }

    @Test
    fun theViewerGoesHomeAndComesBack(): Unit = runBlocking {
        val output = stage.show(player)
        onMain("play") { player.play(stream) }
        assertGoesOn()
        repeat(2) {
            stage.leave()
            val held = await("held") { status is PlaybackStatus.Interrupted }
            assertEquals(PlaybackStatus.Interrupted(PauseReason.Background), held.status)
            delay(500.milliseconds) // the sound that is on its way still counts, and a busy emulator is late
            val before = player.position()
            delay(500.milliseconds)
            assertEquals(before, player.position())
            stage.comeBack()
            assertGoesOn()
            withTimeout(5.seconds) { val _ = output.hasPicture.first { it } }
            assertShowsPictures("the stream")
        }
    }

    @Test
    fun anotherAppTakesTheSound(): Unit = runBlocking {
        val _ = stage.show(player)
        onMain("play") { player.play(stream) }
        assertGoesOn()
        other.start(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        await("held") { status == PlaybackStatus.Interrupted(PauseReason.OtherApp) }
        other.stop()
        assertGoesOn()
        other.start(AudioManager.AUDIOFOCUS_GAIN)
        await("stopped") { status == PlaybackStatus.Paused(PauseReason.OtherApp) }
        onMain("play") { player.play() }
        assertGoesOn()
    }

    @Test
    fun whatFailsCanBeTriedAgain(): Unit = runBlocking {
        val _ = stage.show(player)
        val missing = Media(server.at("nothing.mp4"), id = "film")
        onMain("play") { player.play(missing) }
        val failed = await("failed") { error != null }
        assertEquals(404, assertIs<XvpException.Http>(failed.error).status)
        assertEquals(false, withTimeout(5.seconds) { player.awaitReady() })
        // The app knows a better address, and the item is the same.
        onMain("play") { player.play(missing.copy(uri = server.at("Clip.mp4"))) }
        assertGoesOn()
        assertNull(player.state.value.error)
    }
}

/** How bright it is on average, from 0 to 255. */
internal val Bitmap.light: Int
    get() {
        var sum = 0L
        for (x in 0..<width) for (y in 0..<height) {
            val color = getPixel(x, y)
            sum += Color.red(color) + Color.green(color) + Color.blue(color)
        }
        return (sum / (width * height * 3)).toInt()
    }
