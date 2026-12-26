@file:OptIn(InternalXvpApi::class, ExperimentalCoroutinesApi::class)

package com.xvpfoundation.xvp.downloads

import com.xvpfoundation.xvp.DownloadProblem
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.MediaRequest
import com.xvpfoundation.xvp.MediaSink
import com.xvpfoundation.xvp.NEARBY
import com.xvpfoundation.xvp.RequestPurpose
import com.xvpfoundation.xvp.SubtitleFile
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.asOneItem
import com.xvpfoundation.xvp.downloads.DownloadStatus.Done
import com.xvpfoundation.xvp.downloads.DownloadStatus.Failed
import com.xvpfoundation.xvp.downloads.DownloadStatus.Paused
import com.xvpfoundation.xvp.downloads.DownloadStatus.Running
import com.xvpfoundation.xvp.downloads.DownloadStatus.Waiting
import com.xvpfoundation.xvp.test.checkMediaLoader
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.withContext
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.shadows.ShadowLog

@RunWith(RobolectricTestRunner::class)
class DownloadsTest {

    private val media = Media("$FILM?token=1", id = "film", title = "Film")

    private fun Downloads.status(id: String = "film") = items.value.find { it.media.id == id }?.status

    @Test
    fun aFilmPlaysWithoutTheServer() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        downloads.add(media)
        downloads.run()
        val download = downloads.items.value.single()
        assertEquals(Download(media, Done, receivedBytes = 5500, totalBytes = 5500), download)
        stage.server.goAway()
        checkMediaLoader(downloads.loader, media.uri, film())
        // After the start of a new process, too.
        checkMediaLoader(stage.open().loader, media.uri, film())
    }

    @Test
    fun whatIsNotHereComesFromTheServer() = stage { stage ->
        stage.server.files[FILM] = film()
        stage.server.files[OTHER] = film(900)
        val downloads = stage.open()
        checkMediaLoader(downloads.loader, OTHER, film(900))
        downloads.add(media)
        downloads.run()
        checkMediaLoader(downloads.loader, OTHER, film(900))
        // The same item with an address that the download does not have.
        assertContentEquals(film(900), downloads.loader.read(MediaRequest(OTHER, mediaId = "film")))
    }

    /** The player must not take the speed of the disk for that of the network. */
    @Test
    fun anAnswerSaysThatItComesFromTheDisk() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        downloads.add(media)
        suspend fun isNearby(range: LongRange? = null): Boolean {
            val headers = HashMap<String, String>()
            val _ = downloads.loader.read(MediaRequest(FILM, range = range), headers)
            return NEARBY in headers
        }
        assertFalse(isNearby())
        downloads.run()
        assertTrue(isNearby())
        assertTrue(isNearby(range = 0L..9L))
    }

    /** The disk is copied while a piece arrives, and that is what the next process finds. */
    @Test
    fun theProcessCanEndAtAnyMoment() = stage { stage ->
        stage.server.files[FILM] = film()
        var steps = 0
        stage.server.onWrite = { steps++ }
        stage.open().run {
            add(media)
            run()
        }
        val pieces = steps
        assertTrue(pieces > 10)
        for (last in 1..pieces) {
            val before = Files.createTempDirectory("before").toFile()
            val after = Files.createTempDirectory("after").toFile()
            var count = 0
            stage.server.onWrite = {
                if (++count == last) before.copyRecursively(after, overwrite = true)
                if (count >= last) awaitCancellation()
            }
            val downloads = stage.open(before)
            downloads.add(media)
            val job = launch { downloads.run() }
            advanceTimeBy(5.seconds)
            job.cancel()
            stage.server.onWrite = {}
            stage.server.requests.clear()
            val next = stage.open(after)
            assertEquals(Waiting, next.status(), "$last")
            val here = Folder(after.listFiles()!!.single()).files.list()!!.count { it.startsWith("film-") }
            next.run()
            assertEquals(Done, next.status(), "$last")
            assertEquals(6 - here, stage.server.requests.count { it.purpose == RequestPurpose.Media }, "$last")
            assertContentEquals(film(), next.loader.read(MediaRequest(media.uri, mediaId = "film")), "$last")
            val names = Folder(after.listFiles()!!.single()).files.list().orEmpty()
            assertTrue(names.none { it.startsWith("_") }, "$last: ${names.toList()}")
            before.deleteRecursively()
            after.deleteRecursively()
        }
    }

    @Test
    fun aDownloadPausesAndGoesOn() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        stage.server.onWrite = { if (it.range!!.first >= 2000) awaitCancellation() }
        downloads.add(media)
        val job = launch { downloads.run() }
        advanceTimeBy(5.seconds)
        assertEquals(Running, downloads.status())
        val fraction = checkNotNull(downloads.items.value.single().fraction)
        assertTrue(fraction > 0.3f)
        downloads.pause("film")
        advanceTimeBy(5.seconds)
        assertEquals(Paused, downloads.status())
        assertTrue(job.isCompleted)
        assertEquals(Paused, stage.open().status())

        stage.server.onWrite = {}
        stage.server.requests.clear()
        downloads.resume("film")
        assertEquals(fraction, downloads.items.value.single().fraction)
        downloads.run()
        assertEquals(Done, downloads.status())
        assertEquals(4, stage.server.requests.count { it.purpose == RequestPurpose.Media })
    }

    @Test
    fun whoeverPausesAndGoesOnAtOnceDisturbsNothing() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        downloads.add(media)
        val job = launch { downloads.run() }
        stage.server.onWrite = {
            downloads.pause("film")
            downloads.resume("film")
        }
        advanceTimeBy(1.minutes)
        assertTrue(job.isCompleted)
        assertEquals(Done, downloads.status())
    }

    @Test
    fun removingDeletesEverything() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        stage.server.onWrite = { awaitCancellation() }
        downloads.add(media)
        val job = launch { downloads.run() }
        advanceTimeBy(5.seconds)
        downloads.remove("film")
        advanceTimeBy(1.seconds)
        assertTrue(job.isCompleted)
        assertEquals(emptyList(), downloads.items.value)
        assertEquals(emptyList(), stage.directory.list()!!.toList())
        // And it can come again.
        stage.server.onWrite = {}
        downloads.add(media)
        downloads.run()
        assertEquals(Done, downloads.status())
        downloads.remove("film")
        runCurrent()
        stage.server.requests.clear()
        val _ = downloads.loader.read(MediaRequest(media.uri, mediaId = "film"))
        assertEquals(1, stage.server.requests.size)
    }

    /** The version is the only thing that tells the engine whether the disk has the film that it has begun with. */
    @Test
    fun aFilmFromTheServerGoesOnFromTheDiskOnlyWithTheSameVersion() = stage { stage ->
        stage.server.files[FILM] = film()
        fun request(first: Long) = MediaRequest(FILM, range = first..first + 999, mediaId = "film")
        // What the server says for each part, what the disk says then, and whether an open film goes on there.
        val servers: List<Triple<(Long) -> String?, String?, Boolean>> =
            listOf(
                Triple({ _ -> "\"1\"" }, "\"1\"", true),
                Triple({ _ -> "W/\"1\"" }, null, true),
                Triple({ _ -> null }, null, true),
                Triple({ first -> "\"1\"".takeIf { first < 3000 } }, null, false),
                Triple({ first -> "\"${first / 3000}\"" }, null, false),
            )
        for ((version, expected, goesOn) in servers) {
            stage.server.change = { request, status, headers ->
                val tag = version(request.range?.first ?: 0)
                status to if (tag == null) headers else headers + ("etag" to tag)
            }
            val downloads = stage.open()
            asOneItem {
                assertContentEquals(film().copyOf(1000), downloads.loader.read(request(0)))
                downloads.add(media)
                downloads.run()
                assertEquals(Done, downloads.status())
                stage.server.requests.clear()
                // The engine compares the version of all that it reads of a film.
                for (purpose in listOf(RequestPurpose.Media, RequestPurpose.Thumbnail, RequestPurpose.Subtitles)) {
                    val headers = HashMap<String, String>()
                    val part = request(2000).copy(purpose = purpose)
                    assertContentEquals(film().copyOfRange(2000, 3000), downloads.loader.read(part, headers))
                    if (goesOn) assertEquals(expected, headers["ETag"], "$purpose")
                }
                assertEquals(if (goesOn) 0 else 3, stage.server.requests.size)
            }
            // Whoever comes now finds it on the disk in any case, also after a new start.
            for (loader in listOf(downloads.loader, stage.open().loader)) {
                stage.server.requests.clear()
                val headers = HashMap<String, String>()
                assertContentEquals(film(), loader.read(MediaRequest(FILM, mediaId = "film"), headers))
                assertEquals(expected, headers["ETag"])
                assertEquals(0, stage.server.requests.size)
            }
            downloads.remove("film")
            runCurrent()
        }
    }

    @Test
    fun whatPlaysStaysUntilThePlayerIsDoneWithIt() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        downloads.add(media)
        downloads.run()
        val request = MediaRequest(media.uri, mediaId = "film")
        asOneItem {
            assertContentEquals(film(), downloads.loader.read(request))
            downloads.remove("film")
            runCurrent()
            assertEquals(emptyList(), downloads.items.value)
            stage.server.requests.clear()
            assertContentEquals(film(), downloads.loader.read(request))
            assertEquals(0, stage.server.requests.size)

            // If the process ends now, the next one deletes it.
            val after = Files.createTempDirectory("after").toFile()
            assertTrue(stage.directory.copyRecursively(after, overwrite = true))
            assertEquals(emptyList(), stage.open(after).items.value)
            assertEquals(0, after.list()!!.size)

            // It comes once more beside the old one, and somebody else plays it.
            stage.server.files[FILM] = film(2500)
            downloads.add(media)
            downloads.run()
            assertEquals(2, stage.directory.list()!!.size)
            stage.server.requests.clear()
            asOneItem { assertContentEquals(film(2500), downloads.loader.read(request)) }
            assertContentEquals(film(), downloads.loader.read(request))
            assertEquals(0, stage.server.requests.size)
        }
        runCurrent()
        assertEquals(1, stage.directory.list()!!.size)
        val next = stage.open()
        assertEquals(Done, next.status())
        assertContentEquals(film(2500), next.loader.read(request))
        next.remove("film")
        runCurrent()
        assertEquals(0, stage.directory.list()!!.size)
    }

    @Test
    fun onlyFoldersOfDownloadsAreTouched() = stage { stage ->
        val other = File(stage.directory, "photos/summer.jpg")
        assertTrue(other.parentFile!!.mkdirs())
        other.writeText("a photo")
        val half = File(stage.directory, Folder.nameOf("half"))
        assertTrue(File(half, "files").mkdirs())
        // An app can name its own files like that, too.
        val own = File(stage.directory, Folder.nameOf("own"))
        own.writeText("a letter")
        val _ = stage.open()
        assertEquals("a photo", other.readText())
        assertEquals("a letter", own.readText())
        assertFalse(half.exists())
    }

    @Test
    fun oneComesAfterTheOther() = stage { stage ->
        stage.server.files[FILM] = film()
        stage.server.files[OTHER] = film(2500)
        val downloads = stage.open()
        downloads.add(media)
        downloads.add(Media(OTHER, id = "other"))
        var most = 0
        stage.server.onWrite = { most = maxOf(most, downloads.items.value.count { it.status == Running }) }
        downloads.run()
        assertEquals(1, most)
        assertEquals(listOf("film", "other"), downloads.items.value.map { it.media.id })
        assertTrue(downloads.items.value.all { it.status == Done })
        assertEquals(listOf("film", "other"), stage.open().items.value.map { it.media.id })
    }

    /** On real threads: a job that runs already takes a new one while it is still being written down. */
    @Test
    fun theDiskSaysTheSameAsTheList() = stage { stage ->
        stage.server.files[OTHER] = film(500)
        val downloads =
            Downloads(
                stage.directory,
                stage.server,
                FakePlanner(),
                flowOf(Connection(isOnline = true, isMetered = true)),
                Dispatchers.IO,
                TimeSource.Monotonic,
                free = { Long.MAX_VALUE },
                carrier = { Carrier {} },
            )
        withContext(Dispatchers.IO) {
            downloads.add(media) // waits for another network, so that this does not end
            val job = launch { downloads.run() }
            repeat(300) {
                downloads.add(Media(OTHER, id = "$it"), DownloadOptions(needsUnmetered = false))
                val _ = downloads.items.first { items -> items.any { item -> item.status == Done } }
                downloads.remove("$it")
                val _ = downloads.items.first { items -> items.size == 1 }
            }
            job.cancel()
        }
        assertEquals(emptyList(), ShadowLog.getLogsForTag("XVP").map { it.msg })
    }

    @Test
    fun aNetworkThatCostsMoneyIsLeftAlone() = stage { stage ->
        stage.server.files[FILM] = film()
        stage.server.files[OTHER] = film()
        stage.network.value = Connection(isOnline = true, isMetered = true)
        val downloads = stage.open()
        downloads.add(media)
        downloads.add(Media(OTHER, id = "other"), DownloadOptions(needsUnmetered = false))
        // A job of Android does not wait.
        downloads.run(isPatient = false)
        assertEquals(Waiting, downloads.status())
        assertEquals(Done, downloads.status("other"))
        assertTrue(downloads.isWaitingFor(unmetered = true))
        assertFalse(downloads.isWaitingFor(unmetered = false))
        assertTrue(stage.server.requests.none { it.mediaId == "film" })

        val job = launch { downloads.run() }
        advanceTimeBy(1.minutes)
        assertEquals(Waiting, downloads.status())
        stage.network.value = Connection(isOnline = true)
        job.join()
        assertEquals(Done, downloads.status())
    }

    @Test
    fun aNetworkCanGoAndComeBack() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        stage.server.onWrite = { if (it.range!!.first >= 2000) awaitCancellation() }
        downloads.add(media)
        val job = launch { downloads.run() }
        advanceTimeBy(5.seconds)
        stage.network.value = Connection(isOnline = false)
        advanceTimeBy(1.minutes)
        assertEquals(Waiting, downloads.status())
        stage.server.onWrite = {}
        stage.network.value = Connection(isOnline = true)
        job.join()
        assertEquals(Done, downloads.status())
    }

    @Test
    fun aServerThatStumblesGetsTime() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        downloads.add(media)
        stage.server.change = { _, status, headers -> if (currentTime < 120_000) 503 to emptyMap() else status to headers }
        downloads.run()
        assertEquals(Done, downloads.status())
    }

    @Test
    fun aServerThatStaysAwayEndsTheDownload() = stage { stage ->
        val downloads = stage.open()
        downloads.add(media)
        downloads.run()
        assertEquals("http.404", assertIs<Failed>(downloads.status()).error.code)
        assertTrue(currentTime < 1000, "nobody waits for a film that is gone")

        stage.server.files[FILM] = film()
        stage.server.goAway()
        downloads.resume("film")
        downloads.run()
        assertEquals("network.lost", assertIs<Failed>(downloads.status()).error.code)
        // It is still so after a restart, and the viewer can try again.
        val next = stage.open()
        assertEquals("network.lost", assertIs<Failed>(next.status()).error.code)
        stage.server.change = { _, status, headers -> status to headers }
        next.resume("film")
        next.run()
        assertEquals(Done, next.status())
    }

    @Test
    fun aLiveStreamIsRefused() = stage { stage ->
        stage.server.files[FILM] = "live stream".encodeToByteArray()
        val downloads = stage.open()
        downloads.add(media)
        downloads.run()
        val error = assertIs<Failed>(downloads.status()).error
        assertEquals(DownloadProblem.Live, assertIs<XvpException.Download>(error).problem)
    }

    @Test
    fun aFullDiskHasAnErrorOfItsOwn() = stage { stage ->
        stage.server.files[FILM] = film()
        stage.server.onWrite = { delay(1.seconds) }
        stage.free = { 3000 }
        val downloads = stage.open()
        downloads.add(media)
        downloads.run()
        val error = assertIs<Failed>(downloads.status()).error
        assertEquals(DownloadProblem.Space, assertIs<XvpException.Download>(error).problem)
        stage.free = { 10_000 }
        downloads.resume("film")
        downloads.run()
        assertEquals(Done, downloads.status())
    }

    /** The unfinished files take room as well, and nobody may ask for that twice. */
    @Test
    fun aFilmThatJustFitsIsNotRefused() = stage { stage ->
        stage.server.files[FILM] = film()
        stage.server.onWrite = { delay(1.seconds) }
        stage.free = {
            val files = Folder(stage.directory.listFiles()!!.single()).files.listFiles().orEmpty()
            film().size - files.filter { "film-" in it.name }.sumOf(File::length)
        }
        val downloads = stage.open()
        downloads.add(media)
        downloads.run()
        assertEquals(Done, downloads.status())
        assertEquals(0, stage.free())
    }

    @Test
    fun aDiskThatTakesNothingIsNoLostNetwork() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        downloads.add(media)
        runCurrent()
        // Nothing can be written into a file.
        File(stage.directory.listFiles()!!.single(), "files").writeText("in the way")
        downloads.run()
        assertEquals("storage.failed", assertIs<Failed>(downloads.status()).error.code)
        assertTrue(currentTime < 1000)
    }

    @Test
    fun aNewTokenKeepsWhatIsHere() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        downloads.add(media)
        stage.server.change = { request, status, headers ->
            if (request.range!!.first >= 3000 && "token=1" in request.uri) 403 to emptyMap() else status to headers
        }
        downloads.run()
        assertEquals("http.403", assertIs<Failed>(downloads.status()).error.code)
        stage.server.requests.clear()
        val renewed = media.copy(uri = "$FILM?token=2")
        downloads.add(renewed)
        downloads.run()
        assertEquals(Done, downloads.status())
        assertTrue(stage.server.requests.all { "token=2" in it.uri })
        assertTrue(stage.server.requests.count { it.purpose == RequestPurpose.Media } < 6)
        stage.server.goAway()
        for (uri in listOf(media.uri, renewed.uri)) checkMediaLoader(downloads.loader, uri, film())
    }

    /** The disk knows the address that it got last, and the app can go back to the first one. */
    @Test
    fun theFirstAddressCanComeBack() = stage { stage ->
        val first = Media("https://a.example.com/film.mp4", id = "film")
        val second = first.copy(uri = "https://b.example.com/film.mp4")
        for (media in listOf(first, second)) {
            stage.open().run {
                add(media)
                run()
                assertEquals("http.404", assertIs<Failed>(status()).error.code)
            }
        }
        stage.server.files[first.uri] = film()
        stage.server.requests.clear()
        val downloads = stage.open()
        downloads.add(first)
        downloads.run()
        assertEquals(Done, downloads.status())
        assertTrue(stage.server.requests.all { it.uri == first.uri })
    }

    /** Some servers have the token in the path. The files answer to the first address, the player asks for the last. */
    @Test
    fun theWholeAddressCanChange() = stage { stage ->
        stage.server.files["https://example.com/1/film.mp4"] = film()
        stage.server.files["https://example.com/2/film.mp4"] = film()
        val downloads = stage.open()
        val first = Media("https://example.com/1/film.mp4", id = "film")
        val second = first.copy(uri = "https://example.com/2/film.mp4")
        stage.server.onWrite = { if (it.range!!.first >= 2000) awaitCancellation() }
        downloads.add(first)
        val job = launch { downloads.run() }
        advanceTimeBy(5.seconds)
        stage.server.onWrite = {}
        stage.server.requests.clear()
        downloads.add(second)
        job.join()
        assertEquals(Done, downloads.status())
        assertTrue(stage.server.requests.all { "/2/" in it.uri })
        stage.server.goAway()
        for (uri in listOf(first.uri, second.uri)) checkMediaLoader(downloads.loader, uri, film())
    }

    @Test
    fun subtitlesAndArtworkOfTheAppComeWithIt() = stage { stage ->
        val text = "WEBVTT".encodeToByteArray()
        stage.server.files[FILM] = film()
        stage.server.files["https://example.com/de.vtt"] = text
        stage.server.files["https://example.com/poster.jpg"] = film(700)
        val full =
            media.copy(
                artwork = "https://example.com/poster.jpg",
                subtitles =
                    listOf(
                        SubtitleFile("https://example.com/de.vtt?token=1", "de"),
                        SubtitleFile("https://example.com/missing.vtt", "fr"),
                        SubtitleFile("file:///sdcard/en.srt", "en"),
                    ),
            )
        val downloads = stage.open()
        downloads.add(full)
        downloads.run()
        assertEquals(Done, downloads.status())
        assertTrue(stage.server.requests.none { it.uri.startsWith("file:") })
        assertTrue(stage.server.requests.any { it.purpose == RequestPurpose.Artwork })
        stage.server.goAway()
        fun request(uri: String) = MediaRequest(uri, mediaId = "film")
        assertContentEquals(text, downloads.loader.read(request("https://example.com/de.vtt?token=2")))
        assertContentEquals(film(700), downloads.loader.read(request("https://example.com/poster.jpg")))
        assertContentEquals(film(), downloads.loader.read(request(FILM)))

        // The same film with another picture.
        stage.server.change = { _, status, headers -> status to headers }
        stage.server.files["https://example.com/new.jpg"] = film(800)
        stage.server.requests.clear()
        downloads.add(full.copy(artwork = "https://example.com/new.jpg"))
        downloads.run()
        assertEquals(Done, downloads.status())
        assertTrue(stage.server.requests.none { it.purpose == RequestPurpose.Media })
        stage.server.goAway()
        assertContentEquals(film(800), downloads.loader.read(request("https://example.com/new.jpg")))
    }

    @Test
    fun aFilmStaysThereWhileItsNewPictureIsMissing() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        downloads.add(media)
        downloads.run()
        stage.network.value = Connection(isOnline = true, isMetered = true)
        downloads.add(media.copy(artwork = "https://example.com/new.jpg"))
        runCurrent()
        assertEquals(Waiting, downloads.status())
        stage.server.goAway()
        checkMediaLoader(downloads.loader, FILM, film())
        checkMediaLoader(stage.open().loader, FILM, film())
        downloads.pause("film")
        runCurrent()
        assertEquals(Paused, downloads.status())
        checkMediaLoader(downloads.loader, FILM, film())
        // But not once its files are gone, whatever the status is.
        assertTrue(Folder(stage.directory.listFiles()!!.single()).files.deleteRecursively())
        stage.server.change = { _, status, headers -> status to headers }
        assertContentEquals(film(), downloads.loader.read(MediaRequest(FILM, mediaId = "film")))
        runCurrent()
        assertEquals(Paused, downloads.status())
        assertEquals(0, downloads.items.value.single().receivedBytes)
        stage.network.value = Connection(isOnline = true)
        downloads.resume("film")
        downloads.run()
        stage.server.goAway()
        checkMediaLoader(downloads.loader, FILM, film())
    }

    /** The engine tries again after a lost connection, and then the server has all of it. */
    @Test
    fun aFilmGoesOnAtTheServerIfAPartOfItIsGone() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        downloads.add(media)
        downloads.run()
        val files = Folder(stage.directory.listFiles()!!.single()).files.listFiles()!!.sortedBy { it.name }
        assertTrue(files.size > 1 && files.last().delete())
        val request = MediaRequest(FILM, mediaId = "film")
        asOneItem {
            assertFailsWith<IOException> { downloads.loader.read(request) }
            assertContentEquals(film(), downloads.loader.read(request))
        }
    }

    @Test
    fun aFilmIsGoodWithoutItsPicture() = stage { stage ->
        stage.server.files[FILM] = film()
        stage.server.files["https://example.com/de.vtt"] = film(300)
        var tries = 0
        stage.server.change = { request, status, headers ->
            // One host is gone, and the other one stumbles.
            if ("dead" in request.uri) throw IOException("Nobody has this name")
            if (request.purpose == RequestPurpose.Subtitles && tries++ == 0) 503 to emptyMap() else status to headers
        }
        val full =
            media.copy(
                artwork = "https://dead.example.com/poster.jpg",
                subtitles = listOf(SubtitleFile("https://example.com/de.vtt", "de")),
            )
        val downloads = stage.open()
        downloads.add(full)
        downloads.run()
        assertEquals(Done, downloads.status())
        assertTrue(currentTime < 60_000, "nobody waits long for a picture")
        // The film comes first.
        val purposes = stage.server.requests.map { it.purpose }
        assertTrue(purposes.lastIndexOf(RequestPurpose.Media) < purposes.indexOf(RequestPurpose.Artwork))
        // Nor does it begin again for that, which would take the film from a viewer without a network.
        downloads.add(full)
        runCurrent()
        assertEquals(Done, downloads.status())
        stage.server.goAway()
        checkMediaLoader(downloads.loader, FILM, film())
        assertContentEquals(film(300), downloads.loader.read(MediaRequest(full.subtitles.single().uri, mediaId = "film")))
    }

    /** Then the order says which is which, also after a new token. */
    @Test
    fun picturesAndSubtitlesCanDifferOnlyInTheirQuery() = stage { stage ->
        stage.server.files[FILM] = film()
        stage.server.files["https://example.com/get"] = film(300)
        val downloads = stage.open()
        fun uri(name: String, token: Int) = "https://example.com/get?file=$name&token=$token"
        fun media(token: Int) =
            media.copy(artwork = uri("poster", token), subtitles = listOf(SubtitleFile(uri("de", token), "de")))
        downloads.add(media(token = 1))
        downloads.run()
        assertEquals(2, stage.server.requests.count { it.uri.startsWith("https://example.com/get") })
        downloads.add(media(token = 2))
        runCurrent()
        assertEquals(Done, downloads.status())
        stage.server.goAway()
        for (name in listOf("poster", "de")) {
            assertContentEquals(film(300), downloads.loader.read(MediaRequest(uri(name, token = 2), mediaId = "film")))
        }
    }

    @Test
    fun filesThatAreGoneComeAgain() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        downloads.add(media)
        downloads.run()
        assertTrue(Folder(stage.directory.listFiles()!!.single()).files.deleteRecursively())
        assertContentEquals(film(), downloads.loader.read(MediaRequest(FILM, mediaId = "film")))
        runCurrent()
        assertEquals(Waiting, downloads.status())
        downloads.run()
        stage.server.goAway()
        checkMediaLoader(downloads.loader, FILM, film())
    }

    /** It must not wait for ever for an answer that nobody has understood. */
    @Test
    fun aLoaderThatTalksNonsenseEndsTheDownload() = stage { stage ->
        stage.server.files[FILM] = film()
        stage.server.change = { _, _, _ -> -1 to emptyMap() }
        val downloads = stage.open()
        downloads.add(media)
        downloads.run()
        assertIs<XvpException.Internal>(assertIs<Failed>(downloads.status()).error)
    }

    @Test
    fun aWrongAnswerIsNotStored() = stage { stage ->
        stage.server.files[FILM] = film()
        val wrong: List<(MediaRequest, Map<String, String>) -> Pair<Int, Map<String, String>>> =
            listOf(
                // It ignores the range.
                { _, headers -> 200 to headers },
                { _, headers -> 206 to headers + ("Content-Range" to "bytes 0-999/5500") },
            )
        for (answer in wrong) {
            val downloads = stage.open()
            downloads.add(media)
            stage.server.change = { request, status, headers ->
                if (request.range!!.first == 3000L) answer(request, headers) else status to headers
            }
            downloads.run()
            assertEquals("media.damaged", assertIs<Failed>(downloads.status()).error.code)
            downloads.remove("film")
            runCurrent()
        }
    }

    @Test
    fun androidIsAskedOnlyIfSomethingWaits() = stage { stage ->
        stage.server.files[FILM] = film()
        val downloads = stage.open()
        assertEquals(emptyList(), stage.carried)
        downloads.add(media)
        runCurrent()
        assertEquals(setOf(true), stage.carried.last())
        downloads.add(Media(OTHER, id = "other"), DownloadOptions(needsUnmetered = false))
        runCurrent()
        assertEquals(setOf(true, false), stage.carried.last())
        stage.carried.clear()
        // A new process goes on by itself.
        val _ = stage.open()
        assertEquals(1, stage.carried.size)
        downloads.remove("film")
        downloads.pauseAll()
        runCurrent()
        stage.carried.clear()
        downloads.carryOn()
        runCurrent()
        assertEquals(emptyList(), stage.carried)
        assertEquals(Paused, downloads.status("other"))
        assertNotEquals(0, stage.directory.list()!!.size)
    }

    private companion object {
        const val FILM = "https://example.com/film.mp4"
        const val OTHER = "https://example.com/other.mp4"
    }
}

/** All that a loader answers. What it says before goes into [headers]. */
@OptIn(InternalXvpApi::class)
internal suspend fun MediaLoader.read(request: MediaRequest, headers: MutableMap<String, String>? = null): ByteArray {
    val bytes = ByteArrayOutputStream()
    load(
        request,
        object : MediaSink {
            override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) {
                assertTrue(status in 200..299, "$status")
                headers().putAll(headers)
            }

            override suspend fun write(bytes: ByteBuffer) {
                val piece = ByteArray(bytes.remaining())
                val _ = bytes.get(piece)
                bytes().write(piece)
            }

            private fun bytes() = bytes

            private fun headers() = headers ?: mutableMapOf()
        },
    )
    return bytes.toByteArray()
}
