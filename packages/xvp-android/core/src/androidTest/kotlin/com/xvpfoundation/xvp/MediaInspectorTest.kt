package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.Color
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.measureTimedValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import mockwebserver3.MockResponse
import okio.Buffer
import org.junit.Rule
import org.junit.runner.RunWith

/** Looks into media of all kinds. */
@RunWith(AndroidJUnit4::class)
class MediaInspectorTest {

    @get:Rule val strict = StrictRule()

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val server = MediaServer()
    private val inspector = MediaInspector(context)

    @AfterTest
    fun close(): Unit = server.close()

    private fun raw(name: String) = Media("android.resource://${context.packageName}/raw/$name")

    private fun asset(name: String) = Media("file:///android_asset/$name")

    private suspend fun inspect(media: Media): MediaInfo {
        val (info, time) = measureTimedValue { inspector.inspect(media) }
        Log.i("XVPTest", "After $time: $info")
        return info
    }

    @Test
    fun aFilmSaysWhatIsInIt(): Unit = runBlocking {
        val info = inspect(asset("Tracks.mkv"))
        assertEquals(4, info.duration?.inWholeSeconds)
        assertFalse(info.isLive)
        assertEquals(VideoSize(128, 72), info.videoSize)
        assertEquals("video/avc", info.tracks.video.single().mimeType)
        assertEquals(listOf("en", "fr"), info.tracks.audio.map { it.language })
        assertEquals(listOf("en"), info.tracks.subtitles.map { it.language })
        assertEquals(listOf(Chapter("Opening", 0.seconds, 2.seconds), Chapter("Closing", 2.seconds, 4.seconds)), info.chapters)
        assertNull(info.problem)
    }

    @Test
    fun aSongSaysWhoSings(): Unit = runBlocking {
        val info = inspect(raw("song"))
        assertEquals(listOf("A song", "Somebody", "All of it"), info.metadata.run { listOf(title, artist, album) })
        assertEquals(3, info.duration?.inWholeSeconds)
        assertNull(info.videoSize)
        assertNull(info.problem)
    }

    @Test
    fun aStreamHasItsBestQualityFirst(): Unit = runBlocking {
        for (name in listOf("master.m3u8", "manifest.mpd")) {
            val info = inspect(Media(server.at("stream/$name")))
            assertEquals(12.seconds, info.duration)
            assertEquals(VideoSize(320, 180), info.videoSize)
            assertEquals(listOf(180, 90), info.tracks.video.map { it.size?.height })
            assertEquals(listOf("en", "de"), info.tracks.audio.map { it.language })
            assertNull(info.problem)
        }
    }

    @Test
    fun whatThisDeviceCannotPlayIsNoFailure(): Unit = runBlocking {
        for (name in listOf("Deep.mkv", "Styled.ass")) assertIs<XvpException.Unsupported>(inspect(asset(name)).problem)
    }

    @Test
    fun whatCannotBeReadFails(): Unit = runBlocking {
        val broken = File(context.cacheDir, "nothing.mp4").apply { writeText("") }
        assertEquals(404, assertFailsWith<XvpException.Http> { inspector.inspect(Media(server.at("film.mp4"))) }.status)
        assertFailsWith<XvpException.Http> { inspector.thumbnail(Media(server.at("film.mp4"))) }
        assertFailsWith<XvpException.Storage> { inspector.inspect(asset("missing.mp4")) }
        assertFailsWith<XvpException.Blocked> { inspector.inspect(Media("${ClipProvider.ADDRESS}/secret")) }
        assertFailsWith<XvpException.Damaged> { inspector.inspect(Media(broken.path)) }
    }

    @Test
    fun aFilmHasAPictureForEachMoment(): Unit = runBlocking {
        val dark = assertNotNull(inspector.thumbnail(raw("dark"), 1.seconds))
        assertEquals(160 to 90, dark.width to dark.height)
        assertTrue(dark.brightness < 10, "${dark.brightness}")
        val (bright, time) = measureTimedValue { inspector.thumbnail(raw("dark"), 4.seconds, maxSize = 80) }
        Log.i("XVPTest", "A picture after $time")
        assertEquals(80 to 45, assertNotNull(bright).run { width to height })
        assertTrue(bright.brightness > 50, "${bright.brightness}")
        // The first and the last ones are the nearest to a moment that is not there.
        assertTrue(assertNotNull(inspector.thumbnail(raw("dark"), (-1).seconds)).brightness < 10)
        assertTrue(assertNotNull(inspector.thumbnail(raw("dark"), 100.seconds)).brightness > 50)
    }

    @Test
    fun aPictureForAListShowsMoreThanBlack(): Unit = runBlocking {
        val (picture, time) = measureTimedValue { inspector.thumbnail(raw("dark")) }
        Log.i("XVPTest", "A picture with light after $time")
        assertTrue(assertNotNull(picture).brightness > 50)
        val cover = assertNotNull(inspector.thumbnail(raw("song"), maxSize = 100))
        assertEquals(100 to 100, cover.width to cover.height)
        assertNull(inspector.thumbnail(raw("song"), 1.seconds))
        // Only the part that somebody wants to play counts.
        val part = raw("dark").copy(clip = 0.seconds..2.seconds)
        assertTrue(assertNotNull(inspector.thumbnail(part)).brightness < 10)
    }

    @Test
    fun aStreamHasThePicturesOfItsTimeline(): Unit = runBlocking {
        val stream = Media(server.at("stream/master.m3u8"))
        val pictures = listOf(1, 5, 9).map { assertNotNull(inspector.thumbnail(stream, it.seconds, maxSize = 80)) }
        for (picture in pictures) assertEquals(80 to 45, picture.width to picture.height)
        assertFalse(pictures[0].sameAs(pictures[1]))
        assertNotNull(inspector.thumbnail(stream))
    }

    @Test
    fun aListNamesWhatToPlay(): Unit = runBlocking {
        val lists =
            mapOf(
                "list.m3u" to "#EXTM3U\n#EXTINF:-1,Café\nnews.m3u8\n#EXTINF:-1,\n/film.mp4\n".toByteArray(Charsets.ISO_8859_1),
                "list.pls" to "[playlist]\nFile1=news.m3u8\nTitle1=Café\nFile2=/film.mp4\n".toByteArray(Charsets.UTF_16),
            )
        server.trouble = { request -> lists[request.name]?.let { MockResponse.Builder().body(Buffer().write(it)).build() } }
        val entries = listOf(Media(server.at("tv/news.m3u8"), title = "Café"), Media(server.at("film.mp4")))
        for (name in lists.keys) assertEquals(entries, inspector.playlist(server.at("tv/$name")))
        // A stream has the same kind of file, but there is only one thing to play.
        val stream = server.at("stream/master.m3u8")
        assertEquals(listOf(Media(stream)), inspector.playlist(stream))
        // Everything else is one thing to play as well. Nobody loads all of a film to find that out.
        for (single in listOf("data:,These%20are%20only%20words", asset("Clip.mp4").uri, server.at("Clip.mp4"))) {
            assertEquals(listOf(Media(single)), inspector.playlist(single), single)
        }
        assertFailsWith<XvpException.Http> { inspector.playlist(server.at("missing.m3u")) }
        assertFailsWith<XvpException.Storage> { inspector.playlist("/missing.m3u") }
    }

    @Test
    fun typesSayWhetherTheyPlay(): Unit = runBlocking {
        for (type in listOf("video/mp4; codecs=\"avc1.42E01E,mp4a.40.2\"", "video/mp4", "audio/mpeg", "application/x-mpegURL")) {
            assertTrue(inspector.canPlay(type), type)
        }
        for (type in listOf("text/plain", "video/mp4; codecs=\"nope\"", "", "?")) assertFalse(inspector.canPlay(type), type)
    }

    @Test
    fun manyCanAskAtOnce(): Unit = runBlocking {
        val names = List(12) { if (it % 2 == 0) "Tracks.mkv" else "Clip.mp4" }
        val (sizes, time) =
            measureTimedValue { names.map { async { inspector.inspect(asset(it)).videoSize?.height } }.awaitAll() }
        Log.i("XVPTest", "Twelve after $time")
        assertEquals(names.map { if (it == "Clip.mp4") 180 else 72 }, sizes)
    }

    @Test
    fun whoeverNoLongerWantsToKnowIsRidOfIt(): Unit = runBlocking {
        server.trouble = { MockResponse.Builder().headersDelay(30, TimeUnit.SECONDS).build() }
        val (_, time) =
            measureTimedValue {
                assertFailsWith<TimeoutCancellationException> {
                    withTimeout(500.milliseconds) { inspector.inspect(Media(server.at("Clip.mp4"))) }
                }
            }
        assertTrue(time < 1.seconds, "$time")
        val threads = threads()
        assertTrue(threads.none { name -> NativePlayer.Role.entries.any { it.title == name } }, "$threads")
    }

    @Test
    fun nothingIsMadeReadyToBeHeard(): Unit = runBlocking {
        server.trouble = { MockResponse.Builder().headersDelay(30, TimeUnit.SECONDS).build() }
        val look = launch(Dispatchers.Default) { val _ = inspector.inspect(Media(server.at("Clip.mp4"))) }
        withTimeout(5.seconds) { while (NativePlayer.Role.Engine.title !in threads()) delay(10.milliseconds) }
        assertFalse(NativePlayer.Role.Sound.title in threads())
        look.cancelAndJoin()
    }

    /** How the threads of this app are called. Each can end while this looks at it. */
    private fun threads(): List<String> =
        File("/proc/self/task").listFiles().orEmpty().mapNotNull { thread ->
            try {
                File(thread, "comm").readText().trim()
            } catch (_: IOException) {
                null
            }
        }
}

/** From 0 to 255. */
private val Bitmap.brightness: Int
    get() {
        val pixels = IntArray(width * height).also { getPixels(it, 0, width, 0, 0, width, height) }
        return pixels.map { maxOf(Color.red(it), Color.green(it), Color.blue(it)) }.average().toInt()
    }
