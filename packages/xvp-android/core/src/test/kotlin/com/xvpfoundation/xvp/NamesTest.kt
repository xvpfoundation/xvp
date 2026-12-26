package com.xvpfoundation.xvp

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.provider.OpenableColumns
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

/** What a film is called that has no title. */
@OptIn(InternalXvpApi::class)
@RunWith(RobolectricTestRunner::class)
class NamesTest {

    private val files = LocalFiles(RuntimeEnvironment.getApplication())

    private fun nameOf(uri: String): String? = runBlocking { files.name(LocalFiles.addressOf(uri)) }

    @Test
    fun aFileIsCalledAsItsPathSays() {
        assertEquals("My film", nameOf("/storage/emulated/0/Movies/My film.mp4"))
        assertEquals("50% & more", nameOf("/storage/50% & more.mkv"))
        assertEquals("Mein Film", nameOf("file:///storage/Mein%20Film.webm"))
        assertEquals("intro", nameOf("file:///android_asset/intro.mp4"))
    }

    @Test
    fun onlyAnEndingIsLeftOut() {
        val names =
            mapOf(
                "a.mp4" to "a",
                "a.b.m2ts" to "a.b",
                "a.7z" to "a",
                "Vol. 2" to "Vol. 2",
                "Berlin.2026" to "Berlin.2026",
                "Mr.Robot" to "Mr.Robot",
                ".mp4" to ".mp4",
                "film" to "film",
                "film." to "film.",
            )
        assertEquals(names, names.mapValues { (name, _) -> name.withoutEnding() })
    }

    @Test
    fun anotherAppSaysWhatItsFileIsCalled() {
        val _ = Robolectric.buildContentProvider(Shelf::class.java).create("shelf")
        assertEquals("Holiday", nameOf("content://shelf/12"))
        for (path in listOf("nothing", "empty", "secret", "broken")) assertNull(nameOf("content://shelf/$path"), path)
        assertNull(nameOf("content://nobody/12"))
    }

    @Test
    fun whatIsNoFileHasNoName() {
        for (uri in listOf("https://example.com/film.mp4", "data:,film.mp4", "android.resource://com.example/raw/film", "")) {
            assertNull(nameOf(uri), uri)
        }
    }

    /** An app that shares files. */
    class Shelf : ContentProvider() {
        override fun onCreate() = true

        override fun query(uri: Uri, columns: Array<String>?, where: String?, values: Array<String>?, order: String?): Cursor? =
            when (uri.lastPathSegment) {
                "12" -> MatrixCursor(arrayOf(OpenableColumns.DISPLAY_NAME)).apply { addRow(arrayOf("Holiday.mp4")) }
                "empty" -> MatrixCursor(arrayOf(OpenableColumns.DISPLAY_NAME))
                "secret" -> throw SecurityException("Ask the viewer first")
                "broken" -> error("This app has a mistake")
                else -> null
            }

        override fun getType(uri: Uri): String? = null

        override fun insert(uri: Uri, values: ContentValues?): Uri? = null

        override fun delete(uri: Uri, where: String?, values: Array<String>?): Int = 0

        override fun update(uri: Uri, content: ContentValues?, where: String?, values: Array<String>?): Int = 0
    }

    // What a player makes of it

    private class Named(engine: PlayerEngine) : Wire(engine) {
        override suspend fun name(media: Media): String? {
            delay(20.milliseconds)
            return media.uri.takeIf { it.startsWith("/") }?.drop(1)
        }
    }

    @Test
    fun aNameIsTheTitleOfLastResort() = runTest {
        val simulation = Simulation(this, wire = ::Named) { SimulatedItem(metadata = Metadata(title = it.album)) }
        fun titleOf(media: Media): String? {
            simulation.player.open(media)
            simulation.pass(1.seconds)
            return simulation.state.metadata.title
        }
        assertEquals("film", titleOf(Media("/film")))
        assertEquals("Of the app", titleOf(Media("/film", title = "Of the app")))
        assertEquals("In the file", titleOf(Media("/other", album = "In the file")))
        assertNull(titleOf(Media("https://example.com/film")))
        // Nobody sees a name that is gone a moment later.
        assertEquals(listOf(null, "film", "Of the app", "In the file"), simulation.states.map { it.metadata.title }.distinct())
    }

    @Test
    fun aFilmThatCannotPlayHasANameAsWell() = runTest {
        val simulation = Simulation(this, wire = ::Named) { SimulatedItem(error = XvpException.Damaged()) }
        simulation.player.play(Media("/film"))
        simulation.pass(1.seconds)
        assertEquals("film", simulation.state.metadata.title)
    }
}
