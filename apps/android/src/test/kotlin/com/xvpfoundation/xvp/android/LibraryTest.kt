package com.xvpfoundation.xvp.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.net.toUri
import androidx.test.core.app.ApplicationProvider
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.Metadata
import com.xvpfoundation.xvp.PlaybackQueue
import com.xvpfoundation.xvp.PlayerState
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlinx.coroutines.runBlocking
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class LibraryTest {
    private val context = ApplicationProvider.getApplicationContext<Context>()
    private val library = Library(context)
    private val film = Media("https://example.com/film.mp4", title = "Film", mimeType = "video/mp4")

    @Test
    fun whatWasPlayedIsThereAfterTheAppHasEnded() = runBlocking {
        library.add(listOf(Media("https://example.com/first.mp4"), film))
        library.save(film.id, 4.minutes, 10.minutes)

        val again = Library(context)

        assertEquals(library.entries.value, again.entries.value)
        assertEquals(4.minutes, again.load(film.id))
        assertEquals(0.4f, again.entries.value.last().fraction)
        assertEquals("video/mp4", again.entries.value.last().media.mimeType)
    }

    @Test
    fun aFilmThatWasSeenToItsEndStartsOver() = runBlocking {
        library.add(listOf(film))
        library.save(film.id, 4.minutes, duration = null)
        library.save(film.id, null, duration = null)
        assertNull(library.load(film.id))
        assertEquals(film.id, library.entries.value.single().media.id)
    }

    @Test
    fun aSongBeginsAtItsBeginning() = runBlocking {
        library.add(listOf(film))
        library.save(film.id, Duration.ZERO, 4.minutes)
        assertNull(library.load(film.id))
        assertNull(library.entries.value.single().fraction)
    }

    @Test
    fun theSameFilmIsInTheListOnceAndKeepsItsPlace() = runBlocking {
        library.add(listOf(film))
        library.save(film.id, 4.minutes, duration = null)
        library.add(listOf(Media("https://example.com/other.mp4")))
        library.add(listOf(film))
        assertEquals(listOf(film.id, "https://example.com/other.mp4"), library.entries.value.map { it.media.id })
        assertEquals(4.minutes, library.load(film.id))
    }

    @Test
    fun aFileIsCalledAsInItsAppUntilThePlayerFindsATitle() = runBlocking {
        Robolectric.setupContentProvider(FilesOfAnotherApp::class.java, "files")
        val song = Media("content://files/1")
        library.add(listOf(song))
        assertEquals("Night Signal.de", library.entries.value.single().name)

        library.learn(PlayerState(queue = PlaybackQueue(listOf(song)), metadata = Metadata(title = "Three notes")))
        assertEquals("Three notes", library.entries.value.single().name)
        // A title in there would hide the next song of a radio station.
        assertEquals(song, Library(context).entries.value.single().media)
    }

    @Test
    fun severalFilesHaveNamesInThePlaylist() = runBlocking {
        Robolectric.setupContentProvider(FilesOfAnotherApp::class.java, "files")
        val song = Media("content://files/1")
        assertEquals(listOf(song), library.named(listOf(song))) // or nobody would see the title in the file
        val several = library.named(listOf(song, Media("content://files/2", title = "Home")))
        assertEquals(listOf("Night Signal.de", "Home"), several.map { it.title })
    }

    @Test
    fun aRadioStationIsNotCalledLikeItsSong() = runBlocking {
        val radio = Media("https://example.com/radio")
        library.add(listOf(radio))
        val song = Metadata(title = "Three notes", artist = "Café FM", tags = mapOf("icy-name" to "Café FM"))
        library.learn(PlayerState(queue = PlaybackQueue(listOf(radio)), metadata = song))
        assertEquals("Café FM", library.entries.value.single().name)
    }

    @Test
    fun aFileThatLeavesTheListMayNoLongerBeRead() = runBlocking {
        fun readable() = context.contentResolver.persistedUriPermissions.map { "${it.uri}" }.toSet()
        fun file(at: Int) = Media("content://files/$at", title = "File $at")

        library.add(List(14, ::file)) // more than the list keeps
        assertEquals(library.entries.value.map { it.media.uri }.toSet(), readable())
        assertEquals(12, readable().size)

        library.remove(library.entries.value.first())
        assertEquals(List(11) { "content://files/${it + 1}" }.toSet(), readable())
        library.add(List(12) { Media("https://example.com/$it.mp4") })
        assertEquals(emptySet(), readable())
    }

    @Test
    fun otherAppsSendFilesAndLinks() {
        val file = "content://files/1".toUri()
        val view = Intent(Intent.ACTION_VIEW).setDataAndType(file, "video/x-matroska").media().single()
        assertEquals("content://files/1", view.uri)
        assertEquals("video/x-matroska", view.mimeType)

        val text = Intent(Intent.ACTION_SEND).setType("text/plain")
        text.putExtra(Intent.EXTRA_TEXT, "Look at this: https://example.com/film.mp4 It is good")
        assertEquals(listOf("https://example.com/film.mp4"), text.media().map(Media::uri))

        val several = Intent(Intent.ACTION_SEND_MULTIPLE).setType("video/*")
        several.putParcelableArrayListExtra(Intent.EXTRA_STREAM, arrayListOf<Uri>(file, "content://files/2".toUri()))
        assertEquals(listOf("content://files/1", "content://files/2"), several.media().map(Media::uri))
    }

    @Test
    fun aStrangerCannotNameAFileOfThisApp() {
        assertTrue(Intent(Intent.ACTION_VIEW, "file:///data/data/com.example/secret".toUri()).media().isEmpty())
        assertTrue(Intent(Intent.ACTION_MAIN).media().isEmpty())
    }

    @Test
    fun anAddressIsCheckedWhileItIsTyped() {
        assertEquals("https://example.com/a.mp4", assertIs<Address.Valid>(Address.of(" example.com/a.mp4 ")).uri)
        assertEquals("http://example.com", assertIs<Address.Valid>(Address.of("HTTP://example.com")).uri)
        assertEquals(R.string.address_scheme, assertIs<Address.Invalid>(Address.of("ftp://example.com")).reason)
        assertEquals(R.string.address_invalid, assertIs<Address.Invalid>(Address.of("a film")).reason)
        assertEquals(R.string.address_invalid, assertIs<Address.Invalid>(Address.of("https://")).reason)
        val withPassword = assertIs<Address.Invalid>(Address.of("https://name:secret@example.com/a.mp4"))
        assertEquals(R.string.address_password, withPassword.reason)
    }
}
