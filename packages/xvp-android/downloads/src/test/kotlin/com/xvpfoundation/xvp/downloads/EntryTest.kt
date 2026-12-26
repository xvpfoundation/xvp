package com.xvpfoundation.xvp.downloads

import android.os.Build
import com.xvpfoundation.xvp.Chapter
import com.xvpfoundation.xvp.Cmcd
import com.xvpfoundation.xvp.DownloadProblem
import com.xvpfoundation.xvp.Marker
import com.xvpfoundation.xvp.MarkerKind
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.SubtitleFile
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.downloads.DownloadStatus.Failed
import java.io.File
import java.io.IOException
import java.nio.file.Files
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.json.JSONObject
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.O, Build.VERSION_CODES.VANILLA_ICE_CREAM])
class EntryTest {

    private val directory = Files.createTempDirectory("entry").toFile()
    private val folder = Folder(File(directory, "a"))

    /** Says something else than a new one everywhere, so that nothing can be forgotten. */
    private val full =
        Media(
            uri = "https://example.com/ä.m3u8?token=1",
            id = "a / b",
            title = "Title",
            artist = "Artist",
            album = "Album",
            artwork = "https://example.com/a.jpg",
            start = 3.5.seconds,
            clip = 1.minutes..Duration.INFINITE,
            headers = mapOf("Cookie" to "a=1", "X-B" to "2"),
            backups = listOf("https://example.org/a.m3u8"),
            subtitles = listOf(SubtitleFile("https://example.com/a.vtt", "de", "Kinder", isForced = true, isCaptions = true)),
            chapters = listOf(Chapter("One", 0.seconds, 5.seconds), Chapter("Two", 5.seconds)),
            markers = listOf(Marker(MarkerKind.Intro, 1.seconds, 2.seconds), Marker(MarkerKind.Credits, 9.minutes)),
            cmcd = Cmcd("content", "session", inHeaders = true),
            playsAds = false,
            mimeType = "application/x-mpegURL",
        )

    @AfterTest
    fun clean() {
        directory.deleteRecursively()
    }

    @Test
    fun theDiskKeepsAllOfIt() {
        val options = DownloadOptions(1080, listOf("de"), listOf("en", "fr"), needsUnmetered = false)
        val entry =
            Entry(
                full,
                source = "https://example.com/first.m3u8",
                options,
                number = 7,
                DownloadStatus.Paused,
                bytes = 1_000,
                total = 5_000_000_000,
                fraction = 0.25f,
                isComplete = true,
                version = "\"1\"",
                folder = "a",
            )
        folder.write(entry)
        assertEquals(entry, folder.read())
        val small = Entry(Media("a.mp4"), "a.mp4", DownloadOptions(maxHeight = null), number = 1, folder = "a")
        folder.write(small)
        assertEquals(small, folder.read())
        folder.write(small.copy(status = DownloadStatus.Done))
        assertEquals(DownloadStatus.Done, folder.read()?.status)
        // A process that has ended runs nothing.
        folder.write(small.copy(status = DownloadStatus.Running))
        assertEquals(DownloadStatus.Waiting, folder.read()?.status)
    }

    /** Once the status was all that was written about it. */
    @Test
    fun whatWasWrittenBeforeIsStillRead() {
        val item = File(directory, "a/item.json")
        for (status in listOf(DownloadStatus.Done, DownloadStatus.Paused)) {
            val entry = Entry(full, full.uri, DownloadOptions(), number = 1, status, folder = "a")
            folder.write(entry)
            val old = JSONObject(item.readText()).apply { assertEquals(false, remove("isComplete")) }
            item.writeText(old.toString())
            assertEquals(entry.copy(isComplete = status == DownloadStatus.Done, version = ""), folder.read())
        }
    }

    @Test
    fun theDiskKeepsWhyItHasFailed() {
        val error = XvpException.Download(DownloadProblem.Licence)
        folder.write(Entry(full, full.uri, DownloadOptions(), 1, Failed(error)))
        assertEquals("download.licence", assertIs<Failed>(folder.read()?.status).error.code)
        // Another release of the app may not understand it. Then it finds out again.
        File(directory, "a/error").writeText("nonsense")
        assertEquals(DownloadStatus.Waiting, folder.read()?.status)
    }

    /** An app can throw an exception with anything in it. */
    @Test
    fun theDiskKeepsAnErrorThatHoldsAConnection() {
        class Lost(val connection: Any) : IOException("The connection is gone")
        val error = XvpException.Network(cause = Lost(connection = Any()))
        folder.write(Entry(full, full.uri, DownloadOptions(), 1, Failed(error)))
        val kept = assertIs<Failed>(folder.read()?.status).error
        assertEquals("network.lost", kept.code)
        assertEquals("The connection is gone", kept.cause?.message)
    }

    /** It can be open too often, for example. That is no reason to delete a film. */
    @Test
    fun aDownloadThatCannotBeOpenedStays() {
        folder.write(Entry(full, full.uri, DownloadOptions(), 1, DownloadStatus.Done))
        val item = File(directory, "a/item.json")
        val content = item.readBytes()
        assertTrue(item.delete() && item.mkdir()) // nobody can open a folder like a file
        assertEquals(null, folder.read())
        assertTrue(item.delete())
        item.writeBytes(content)
        assertEquals(DownloadStatus.Done, folder.read()?.status)
    }

    @Test
    fun aDiskThatIsFullSaysSo() {
        val texts = listOf("write failed: ENOSPC (No space left on device)", "No space left on device")
        for (text in texts) {
            assertEquals("download.space", IOException(text).asXvpException().code)
            assertEquals("download.space", IOException("open failed", IOException(text)).asXvpException().code)
        }
        assertEquals("storage.failed", IOException("Read-only file system").asXvpException().code)
    }

    @Test
    fun aSizeMakesAFraction() {
        val media = Media("a.mp4")
        assertEquals(null, Download(media, DownloadStatus.Waiting).fraction)
        assertEquals(0.25f, Download(media, DownloadStatus.Running, 1, 4).fraction)
        assertEquals(1f, Download(media, DownloadStatus.Done, 5, 4).fraction)
    }
}
