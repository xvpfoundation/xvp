@file:OptIn(InternalXvpApi::class, ExperimentalCoroutinesApi::class)

package com.xvpfoundation.xvp.downloads

import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.res.Configuration
import android.os.LocaleList
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.xvpfoundation.xvp.DownloadPlanner
import com.xvpfoundation.xvp.DownloadProblem
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.MediaSink
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.downloads.DownloadStatus.Done
import com.xvpfoundation.xvp.downloads.DownloadStatus.Failed
import com.xvpfoundation.xvp.downloads.DownloadStatus.Waiting
import com.xvpfoundation.xvp.sharedByItem
import com.xvpfoundation.xvp.test.checkMediaLoader
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import org.junit.runner.RunWith

/** The rules of the engine, a disk and a player. Only the server and the time are not real. */
@RunWith(AndroidJUnit4::class)
class WholeDownloadTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val server = AssetServer(context)
    private val directory = File(context.cacheDir, "whole")

    private val film = media("Clip.mp4")
    private val hls = media("stream/master.m3u8")
    private val dash = media("stream/manifest.mpd")
    private val locked = media("locked/film.m3u8")
    private val smooth = media("film.ism/Manifest")
    private val all = listOf(film, hls, dash, locked, smooth)
    private val german = DownloadOptions(audioLanguages = listOf("de"), subtitleLanguages = listOf("en"))

    private fun media(name: String) = Media("${AssetServer.ADDRESS}$name?token=1", id = name)

    @AfterTest
    fun clean() {
        directory.deleteRecursively()
    }

    private fun TestScope.open(
        directory: File = this@WholeDownloadTest.directory,
        upstream: MediaLoader = server,
        context: Context = this@WholeDownloadTest.context,
    ) =
        Downloads(
                directory,
                upstream,
                DownloadPlanner.of(context),
                flowOf(Connection(isOnline = true)),
                StandardTestDispatcher(testScheduler),
                testScheduler.timeSource,
                directory::getUsableSpace,
                carrier = { Carrier {} },
            )
            .also { runCurrent() }

    private val Downloads.status
        get() = items.value.single().status

    @Test
    fun aFilmIsTheSameFromTheDisk() = runTest {
        open().run {
            add(film)
            run()
            assertEquals(Done, status)
        }
        checkMediaLoader(open(upstream = NoServer).loader, film.uri, checkNotNull(server.bytes("Clip.mp4")))
    }

    /** The disk is copied while an answer is on its way, and that is what the next process finds. */
    @Test
    fun theProcessCanEndAtEveryStep() = runTest(timeout = 5.minutes) {
        for (media in all) {
            val whole = File(directory, "whole")
            open(whole).run {
                server.requests.clear()
                add(media, german)
                run()
                assertEquals(Done, status, media.id)
            }
            val expected = whole.content()
            val steps = server.requests.size
            Log.i("XVPTest", "${media.id} takes $steps requests and ${expected.size} files")
            for (last in 1..steps) {
                val before = File(directory, "before")
                val after = File(directory, "after")
                var count = 0
                server.onRequest = {
                    if (++count == last) assertTrue(before.copyRecursively(after))
                    if (count >= last) awaitCancellation()
                }
                val downloads = open(before)
                downloads.add(media, german)
                val job = launch { downloads.run() }
                advanceTimeBy(1.minutes)
                job.cancel()
                runCurrent()
                server.onRequest = {}
                val next = open(after)
                assertEquals(Waiting, next.status, "${media.id} $last")
                next.run()
                assertEquals(Done, next.status, "${media.id} $last")
                assertEquals(expected, after.content(), "${media.id} $last")
                assertTrue(before.deleteRecursively() && after.deleteRecursively())
            }
            assertTrue(whole.deleteRecursively())
        }
    }

    /** What is there in the end, without the state, which can say the same in another order. */
    private fun File.content(): Map<String, Int> =
        checkNotNull(listFiles()).single().let { folder ->
            File(folder, "files").listFiles().orEmpty().filter { it.name != DownloadPlanner.STATE }.associate {
                it.name to it.readBytes().contentHashCode()
            }
        }

    @Test
    fun aConnectionCanBreakAtEveryStep() = runTest(timeout = 5.minutes) {
        for (media in all) {
            var count = 0
            server.onRequest = { if (++count % 2 == 1) throw IOException("The connection is gone") }
            val downloads = open()
            downloads.add(media, german)
            downloads.run()
            assertEquals(Done, downloads.status, media.id)
            assertTrue(count > 2)
            downloads.remove(media.id)
            runCurrent()
        }
    }

    @Test
    fun whatCannotBeKeptSaysWhy() = runTest {
        for ((name, problem) in
            mapOf("live.m3u8" to DownloadProblem.Live, "licence.m3u8" to DownloadProblem.Licence)) {
            val downloads = open()
            downloads.add(media(name))
            downloads.run()
            val error = assertIs<Failed>(downloads.status, name).error
            assertEquals(problem, assertIs<XvpException.Download>(error).problem)
            downloads.remove(name)
            runCurrent()
        }
    }

    /** The sound is the one that a player would choose, and no other. */
    @Test
    fun withoutAWishItComesInTheLanguageOfTheViewer() = runTest {
        for ((languages, sound) in mapOf("de-AT,en" to "german", "fr" to "english")) {
            server.requests.clear()
            val configuration = Configuration().apply { setLocales(LocaleList.forLanguageTags(languages)) }
            val viewer =
                object : ContextWrapper(context.createConfigurationContext(configuration)) {
                    override fun getApplicationContext() = this
                }
            val downloads = open(context = viewer)
            downloads.add(hls)
            downloads.run()
            assertEquals(Done, downloads.status)
            val sounds = listOf("german", "english").filter { name -> server.requests.any { "$name.m3u8" in it.uri } }
            assertEquals(listOf(sound), sounds, languages)
            downloads.remove(hls.id)
            runCurrent()
        }
    }

    /** Whatever a loader says, a download does not wait for ever. */
    @Test
    fun aServerCanTalkNonsense() = runTest {
        val withoutLength = MediaLoader { request, sink ->
            server.load(
                request,
                object : MediaSink by sink {
                    override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) =
                        sink.respond(status, headers + ("Content-Length" to "-1"), uri)
                },
            )
        }
        for (media in all) {
            val downloads = open(upstream = withoutLength)
            downloads.add(media)
            downloads.run()
            assertEquals(Done, downloads.status, media.id)
            downloads.remove(media.id)
            runCurrent()
        }
        val downloads = open(upstream = { _, sink -> sink.respond(-1) })
        downloads.add(hls)
        downloads.run()
        assertIs<XvpException.Internal>(assertIs<Failed>(downloads.status).error)
    }

    @Test
    fun everythingPlaysWithoutTheServer() {
        download(all)
        withPlayer(Downloads(context, NoServer, directory).loader) { player ->
            for (media in all) {
                player.play(media)
                val state = player.awaitEnd(media)
                if (media in listOf(hls, dash, smooth)) {
                    assertEquals(listOf("de"), state.tracks.audio.map { it.language }, media.id)
                }
                if (media in listOf(hls, dash)) {
                    assertEquals(listOf("en"), state.tracks.subtitles.map { it.language }, media.id)
                }
            }
        }
    }

    /** The server gives the film a version, and pictures for the timeline come from other parts of the file. */
    @Test
    fun aStoredFilmHasItsThumbnails() {
        download(listOf(film))
        withPlayer(Downloads(context, NoServer, directory).loader) { player ->
            player.play(film)
            val duration = checkNotNull(player.await { it.isPlaying && it.duration != null }.duration)
            for (part in listOf(0.9, 0.5, 0.2)) {
                assertNotNull(withTimeout(20.seconds) { player.thumbnail(duration * part) }, "at $part")
            }
            assertEquals(0, player.statistics().reconnectCount)
            val _ = player.awaitEnd(film)
        }
    }

    /** The network goes just when the download is done, and the player has only half of the film. */
    @Test
    fun aFilmThatPlaysGoesOnFromTheDisk() {
        val half = checkNotNull(server.bytes(film.id)).size / 2
        val isDone = CompletableDeferred<Unit>()
        val upstream = MediaLoader { request, sink ->
            // Only what a player asks for belongs to an item.
            if (server.sharedByItem { AutoCloseable {} } == null) return@MediaLoader server.load(request, sink)
            val left = half - (request.range?.first ?: 0).toInt()
            server.load(
                request,
                object : MediaSink by sink {
                    override suspend fun write(bytes: ByteBuffer) {
                        if (left > 0) sink.write(bytes.apply { limit(minOf(limit(), position() + left)) })
                        isDone.await()
                        throw IOException("The connection is gone")
                    }
                },
            )
        }
        val downloads = Downloads(context, upstream, directory)
        withPlayer(downloads.loader) { player ->
            player.play(film)
            val _ = player.await { it.isPlaying }
            downloads.add(film, DownloadOptions(needsUnmetered = false))
            withTimeout(60.seconds) { downloads.run() }
            assertEquals(Done, downloads.status)
            isDone.complete(Unit)
            val _ = player.awaitEnd(film)
            // After an error it would go on, too, but not at once.
            assertEquals(0, player.statistics().reconnectCount)
        }
    }

    @Test
    fun aStreamThatPlaysCanBeRemoved() {
        download(listOf(locked))
        val downloads = Downloads(context, NoServer, directory)
        val isRemoved = CompletableDeferred<Unit>()
        val loader = MediaLoader { request, sink ->
            if (Regex("-0000[4-9]-") in request.uri) isRemoved.await()
            downloads.loader.load(request, sink)
        }
        withPlayer(loader) { player ->
            player.play(locked)
            val _ = player.await { it.isPlaying }
            downloads.remove(locked.id)
            val _ = withTimeout(10.seconds) { downloads.items.first { it.isEmpty() } }
            delay(1.seconds) // or nobody has tried to delete anything yet
            isRemoved.complete(Unit)
            val _ = player.awaitEnd(locked)
            assertEquals(1, directory.list()?.size)
            player.stop()
            withTimeout(10.seconds) { while (directory.list()?.size != 0) delay(50.milliseconds) }
        }
    }

    private fun download(media: List<Media>) = runTest {
        val downloads = open()
        for (one in media) downloads.add(one, german)
        downloads.run()
        assertTrue(downloads.items.value.all { it.status == Done }, "${downloads.items.value}")
    }

    /** Runs [use] with a player on the screen. */
    private fun withPlayer(loader: MediaLoader, use: suspend (XvpPlayer) -> Unit) {
        val activity =
            instrumentation.startActivitySync(
                Intent(context, FilmActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            ) as FilmActivity
        val player = XvpPlayer(context, loader = loader)
        instrumentation.runOnMainSync { activity.video.player = player }
        try {
            runBlocking { use(player) }
        } finally {
            instrumentation.runOnMainSync { activity.finish() }
            player.close()
        }
    }

    private suspend fun XvpPlayer.await(isThere: (PlayerState) -> Boolean): PlayerState {
        val state = withTimeout(60.seconds) { state.first { isThere(it) || it.error != null } }
        assertEquals(null, state.error, state.media?.id)
        return state
    }

    private suspend fun XvpPlayer.awaitEnd(media: Media) = await {
        it.media?.id == media.id && it.status == PlaybackStatus.Ended
    }
}
