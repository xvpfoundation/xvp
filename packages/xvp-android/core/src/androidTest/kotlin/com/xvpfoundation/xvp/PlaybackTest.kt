package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.Color
import android.media.AudioManager
import android.os.Build
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.io.IOException
import kotlin.math.abs
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.measureTime
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import mockwebserver3.MockResponse
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** The engine with real media: from a server, from files and from the app itself. */
@RunWith(AndroidJUnit4::class)
class PlaybackTest {

    private val stage = StageRule()

    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(stage)

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val server = MediaServer()
    private val player = TestPlayer()

    @BeforeTest
    fun open(): Unit = stage.show(player)

    @AfterTest
    fun close(): Unit = runBlocking {
        player.close()
        player.engine.awaitClosed()
        server.close()
    }

    @Test
    fun streamsPlay(): Unit = runBlocking {
        for (name in listOf("master.m3u8", "manifest.mpd")) {
            val start = measureTime {
                player.open(server.at("stream/$name"))
                player.awaitReady()
            }
            Log.i("XVPTest", "$name begins after $start")
            assertEquals(12.seconds, player.now.timeline?.end)
            player.awaitPosition(1.seconds) // a sound device takes a moment
            val passed = measureTime { player.awaitPosition(3.seconds) }
            // An emulator that has a lot to do can be slower.
            assertTrue(passed in 1.9.seconds..4.seconds, "$name: $passed")
        }
    }

    @Test
    fun aFilmThatPlaysHasFourThreadsOfOurs(): Unit = runBlocking {
        player.open(server.at("stream/master.m3u8"))
        player.awaitReady()
        player.awaitPosition(6.seconds)
        fun name(thread: File) =
            try {
                File(thread, "comm").readText().trim()
            } catch (_: IOException) {
                "" // it is gone by now
            }
        fun all() = File("/proc/self/task").listFiles().orEmpty().map(::name)
        fun ours() = all().filter { it.startsWith("xvp.") }.sorted()
        // Those that open and close things leave three seconds after the last one, and that can be a decoder for a better
        // picture.
        val expected = listOf("xvp.device", "xvp.engine", "xvp.output", "xvp.sound")
        withTimeoutOrNull(5.seconds) { while (ours() != expected) delay(100.milliseconds) }
        val all = all()
        assertEquals(expected, ours(), "$all")
        // Android starts this one for whoever has no thread for news of the network.
        assertTrue(all.none { it.startsWith("Connectivity") }, "$all")
    }

    @Test
    fun aSeekShowsThePictureOfItsPlace(): Unit = runBlocking {
        player.open(Media(server.at("stream/master.m3u8")), plays = false)
        player.awaitReady()
        val looks =
            listOf(1.seconds, 3.seconds, 9.seconds).map { place ->
                player.awaitReady(player.seek(place))
                assertEquals(place, player.position)
                stage.activity.look()
            }
        // The clip has two scenes, and begins again every four seconds.
        assertTrue(looks[0].differenceTo(looks[2]) * 4 < looks[0].differenceTo(looks[1]))
    }

    @Test
    fun effectsLeaveTheSpeedAsItIs(): Unit = runBlocking {
        player.engine.send(Command.SetEffects(AudioEffects(pitch = 12f, equalizer = List(10) { 6f })))
        player.open(server.at("stream/master.m3u8"))
        player.awaitReady()
        player.awaitPosition(1.seconds)
        val passed = measureTime {
            for (pitch in listOf(-12f, 3f, 0f)) {
                player.engine.send(Command.SetEffects(AudioEffects(pitch, equalizer = List(10) { pitch })))
                player.awaitPosition(checkNotNull(player.position) + 1.seconds)
            }
        }
        // An emulator that has a lot to do can be slower.
        assertTrue(passed in 2.8.seconds..5.seconds, "$passed")
        assertEquals(0, player.engine.statistics().stallCount)
    }

    @Test
    fun theViewerChoosesALanguage(): Unit = runBlocking {
        for (name in listOf("master.m3u8", "manifest.mpd")) {
            player.engine.prefer(PlaybackPreferences(audioLanguages = listOf("de")), view = null)
            player.open(server.at("stream/$name"))
            val offer = checkNotNull(player.await("chosen") { sound != null }.offer)
            assertEquals(listOf("en", "de"), offer.sounds.map { it.language })
            assertEquals(1, player.now.sound, name)
            player.awaitPosition(1.seconds)
            player.engine.send(Command.Select(Lane.Sound, 0))
            player.await("English") { sound == 0 }
            assertTrue(server.count("english.mp4") > 0)
            player.awaitPosition(2.seconds)
        }
    }

    @Test
    fun subtitlesOfAStreamAreShownAtTheirTime(): Unit = runBlocking {
        for (name in listOf("master.m3u8", "manifest.mpd")) {
            player.open(Media(server.at("stream/$name"), start = 4.seconds))
            player.await("an offer") { offer != null }
            player.engine.send(Command.ShowSubtitles(SubtitleChoice.Track(0)))
            val cues = player.await("words") { cues.isNotEmpty() }.cues
            assertEquals(listOf("They sleep, and\nthey dream"), cues.map { it.text }, name)
            player.await("nothing any more") { this.cues.isEmpty() }
            assertTrue(checkNotNull(player.position) in 7.seconds..7.2.seconds, "${player.position}")
        }
    }

    @Test
    fun subtitlesInFilesOfTheirOwnCanBeInOldLetters(): Unit = runBlocking {
        val text = "1\n00:00:00,000 --> 00:00:02,000\nأين هو؟\n"
        server.trouble = { request ->
            MockResponse.Builder().body(okio.Buffer().write(text.toByteArray(charset("windows-1256")))).build().takeIf {
                request.name == "words.srt"
            }
        }
        val files = instrumentation.targetContext.cacheDir
        val file = File(files, "words.srt").apply { writeText("1\n00:00:00,000 --> 00:00:02,000\nWo ist er?\n") }
        val media =
            Media(
                server.at("Clip.mp4"),
                headers = mapOf("Authorization" to "Bearer secret"),
                subtitles = listOf(SubtitleFile(server.at("words.srt"), "ar"), SubtitleFile(file.path, "de")),
            )
        player.open(media, plays = false)
        assertEquals(listOf("ar", "de"), player.awaitReady().offer?.subtitles?.map { it.language })
        assertEquals(0, server.count("words.srt")) // nobody has asked for them yet
        player.engine.send(Command.ShowSubtitles(SubtitleChoice.Track(0), second = 1))
        val cues = player.await("both") { cues.size == 2 }.cues
        assertEquals(setOf("أين هو؟" to false, "Wo ist er?" to true), cues.map { it.text to it.isSecond }.toSet())
        assertEquals("Bearer secret", server.requests.first { it.name == "words.srt" }.headers["Authorization"])
    }

    @Test
    fun smallPicturesComeFromASheetOrFromTheVideo(): Unit = runBlocking {
        for (name in listOf("manifest.mpd", "master.m3u8")) {
            player.open(Media(server.at("stream/$name")), plays = false)
            player.awaitReady()
            val looks =
                listOf(1.seconds, 7.seconds, 9.seconds).mapIndexed { number, place ->
                    player.engine.send(Command.Preview(number, place, size = 160))
                    val picture = player.await("a small picture") { preview?.number == number }.preview?.picture
                    val bitmap = assertNotNull(player.engine.bitmap(assertNotNull(picture)))
                    assertEquals(160 to 90, bitmap.width to bitmap.height)
                    bitmap
                }
            player.engine.send(Command.Preview(9, null))
            val (first, second, third) = looks
            assertTrue(first.differenceTo(third) * 3 < first.differenceTo(second), name)
        }
    }

    @Test
    fun aFilmPlaysFromAServerWithAndWithoutRanges(): Unit = runBlocking {
        player.open(server.at("Clip.mp4"))
        player.awaitPhase(News.Status.Phase.Ended)
        assertNull(player.now.failure)
        server.trouble = { server.answer(it, hasRanges = false) }
        player.open(server.at("Clip.mp4"))
        player.awaitPhase(News.Status.Phase.Playing)
        player.awaitReady(player.seek(2.seconds))
        player.awaitPhase(News.Status.Phase.Ended)
        assertNull(player.now.failure)
    }

    @Test
    fun eachItemSaysHowLargeItsPicturesAre(): Unit = runBlocking {
        // Before that, Rust only learns how large the buffers are. A decoder that goes on with a smaller film keeps them.
        assumeTrue(Build.VERSION.SDK_INT >= Build.VERSION_CODES.P)
        val small = "android.resource://${instrumentation.context.packageName}/raw/small"
        for (name in listOf("file:///android_asset/Clip.mp4", small, "file:///android_asset/Clip.mp4")) {
            player.open(name)
            val wanted = if (name == small) 160 to 90 else 320 to 180
            player.await("$name with its $wanted", patience = 3.seconds) { size?.let { it.width to it.height } == wanted }
        }
    }

    @Test
    fun aViewerCanGoBackFromTheEnd(): Unit = runBlocking {
        player.open(Media(server.at("Clip.mp4"), start = 3.seconds))
        player.awaitPhase(News.Status.Phase.Ended)
        player.awaitReady(player.seek(1.seconds))
        player.awaitPhase(News.Status.Phase.Playing)
        player.awaitPosition(2.seconds)
        // Whoever has paused in the meantime sees the picture there, and it waits.
        player.awaitPhase(News.Status.Phase.Ended)
        player.setPlaying(false)
        player.awaitReady(player.seek(1.seconds))
        assertEquals(News.Status.Phase.Paused, player.now.phase)
        assertEquals(1.seconds, player.position)
    }

    @Test
    fun aClipEndsAtItsEnd(): Unit = runBlocking {
        for (name in listOf("Clip.mp4", "stream/master.m3u8")) {
            player.open(Media(server.at(name), clip = 1.seconds..2.seconds))
            player.awaitReady()
            player.awaitPhase(News.Status.Phase.Ended)
            assertTrue(checkNotNull(player.position) in 1.9.seconds..2.2.seconds, "$name: ${player.position}")
        }
    }

    @Test
    fun aSongShowsItsCover(): Unit = runBlocking {
        player.open("android.resource://${instrumentation.context.packageName}/raw/song")
        val heard = player.await("a cover") { cover != null && about != null }
        assertEquals("A song", heard.about?.tags?.get("title"))
        val cover = assertNotNull(player.engine.bitmap(checkNotNull(heard.cover)))
        assertEquals(300 to 300, cover.width to cover.height)
        player.awaitPhase(News.Status.Phase.Ended)
    }

    @Test
    fun theArtworkOfAnAppIsLoaded(): Unit = runBlocking {
        val headers = mapOf("Authorization" to "Bearer secret")
        val media = Media(server.at("Clip.mp4"), artwork = server.at("stream/tiles.jpg"), headers = headers)
        val artwork = assertNotNull(player.engine.artwork(media))
        assertEquals(480 to 180, artwork.width to artwork.height)
        assertEquals("Bearer secret", server.requests.single().headers["Authorization"])
        assertNotNull(player.engine.artwork(Media("x", artwork = "file:///android_asset/stream/tiles.jpg")))
        assertNull(player.engine.artwork(Media("x")))
        assertNull(player.engine.artwork(Media("x", artwork = server.at("missing.jpg"))))
        assertNull(player.engine.artwork(Media("x", artwork = server.at("Clip.mp4"))))
    }

    @Test
    fun aSoundDeviceCanBeChosen(): Unit = runBlocking {
        val manager = instrumentation.targetContext.getSystemService(AudioManager::class.java)
        val device = manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS).first()
        player.engine.setAudioDevice(device)
        player.open(server.at("stream/master.m3u8"))
        player.awaitPosition(1.seconds)
        player.engine.setAudioDevice(null)
        player.awaitPosition(2.seconds)
        assertEquals(false, player.now.hasLostDevice)
        assertNull(player.now.failure)
    }
}

/** How much the colors differ, from 0 to 255. */
private fun Bitmap.differenceTo(other: Bitmap): Int {
    var sum = 0L
    for (x in 0..<width) for (y in 0..<height) {
        val (one, two) = getPixel(x, y) to other.getPixel(x, y)
        sum += abs(Color.red(one) - Color.red(two)) + abs(Color.green(one) - Color.green(two)) + abs(Color.blue(one) - Color.blue(two))
    }
    return (sum / (width * height * 3)).toInt()
}
