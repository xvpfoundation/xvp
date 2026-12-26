package com.xvpfoundation.xvp.ffmpeg

import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Matrix
import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.Xvp
import com.xvpfoundation.xvp.XvpPlayer
import java.io.File
import java.nio.ByteBuffer
import kotlin.math.abs
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Ignore
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.runner.RunWith

/** An app that has the add-on, and says nothing about it. */
@RunWith(AndroidJUnit4::class)
class AddOnTest {

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private lateinit var activity: FilmActivity
    private lateinit var player: XvpPlayer

    @BeforeTest
    fun open() {
        val intent = Intent(context, FilmActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        activity = instrumentation.startActivitySync(intent) as FilmActivity
        instrumentation.runOnMainSync {
            player = XvpPlayer(context)
            activity.view.player = player
        }
    }

    @AfterTest
    fun close(): Unit = runBlocking {
        player.close()
        player.awaitClosed()
        instrumentation.runOnMainSync { activity.finish() }
    }

    private suspend fun playToTheEnd(name: String) {
        player.play(Media("file:///android_asset/$name"))
        val last =
            withTimeout(20.seconds) {
                player.state.first { it.status == PlaybackStatus.Ended || it.status is PlaybackStatus.Failed }
            }
        assertEquals<PlaybackStatus>(PlaybackStatus.Ended, last.status, name)
    }

    @Test
    fun itIsFound() {
        assertTrue(Xvp.hasFfmpeg)
    }

    @Test
    fun whatNobodyElseDecodesPlays(): Unit = runBlocking {
        playToTheEnd("Studio.mkv") // ProRes and DTS
        val statistics = player.statistics()
        assertEquals("ffmpeg", statistics.videoDecoder)
        assertEquals("ffmpeg", statistics.audioDecoder)
        assertTrue(statistics.shownPictures > 0)

        player.seekTo(300.milliseconds)
        assertTrue(player.awaitReady())
        val picture = assertNotNull(player.snapshot())
        assertEquals(64 to 48, picture.width to picture.height)
        val colors = IntArray(64 * 48).also { picture.getPixels(it, 0, 64, 0, 0, 64, 48) }.distinct()
        assertTrue(colors.size > 8, "$colors")
    }

    @Test
    fun whatNobodyElseReadsPlays(): Unit = runBlocking {
        playToTheEnd("Old.wmv") // Windows Media
        assertEquals("An old film", player.state.value.metadata.title)
        assertEquals(3, player.state.value.duration?.inWholeSeconds)
        assertEquals("ffmpeg", player.statistics().videoDecoder)

        player.seekTo(2.seconds)
        assertTrue(player.awaitReady())
        val picture = assertNotNull(player.snapshot())
        assertEquals(96 to 64, picture.width to picture.height)
    }

    @Test
    fun aFilmWithoutAnIndexCanBeSearched(): Unit = runBlocking {
        playToTheEnd("Disc.mpg") // MPEG-2, as on a DVD
        for (place in listOf(5.seconds, 1.seconds, 3500.milliseconds)) {
            player.seekTo(place)
            assertTrue(player.awaitReady())
            val picture = assertNotNull(player.snapshot())
            assertEquals(96 to 64, picture.width to picture.height)
        }
    }

    /** A picture of a film, and what the display shows of it, both as wide as they are here. */
    private suspend fun look(address: String): Pair<Bitmap, Bitmap> {
        player.open(Media(address))
        assertTrue(player.awaitReady())
        player.seekTo(1.seconds)
        assertTrue(player.awaitReady())
        val pictures = listOf(player.snapshot(), player.thumbnail(1.seconds))
        val (large, small) = pictures.map { Bitmap.createScaledBitmap(assertNotNull(it), 16, 9, true) }
        return large to small
    }

    /** How far apart two pictures are, from 0 to 255. */
    private fun distance(one: Bitmap, other: Bitmap): Double {
        fun light(picture: Bitmap) =
            IntArray(16 * 9).also { picture.getPixels(it, 0, 16, 0, 0, 16, 9) }.map { Color.green(it) }
        return light(one).zip(light(other)) { a, b -> abs(a - b) }.average()
    }

    private fun mirror(picture: Bitmap): Bitmap {
        val flip = Matrix().apply { setScale(-1f, 1f) }
        return Bitmap.createBitmap(picture, 0, 0, picture.width, picture.height, flip, false)
    }

    @Test
    fun aMirroredFilmIsShownMirrored(): Unit = runBlocking {
        // The film says that left and right change places, as some front cameras do.
        val bytes = context.assets.open("Clip.mp4").use { it.readBytes() }
        val header = String(bytes, Charsets.ISO_8859_1).indexOf("tkhd")
        ByteBuffer.wrap(bytes).putInt(header + 44, -0x10000)
        val mirrored = File(context.cacheDir, "Mirrored.mp4").apply { writeBytes(bytes) }

        val (plain, plainSmall) = look("file:///android_asset/Clip.mp4")
        val (flipped, flippedSmall) = look(mirrored.toURI().toString())
        assertEquals("ffmpeg", player.statistics().videoDecoder) // those of a device cannot do that
        for ((one, other) in listOf(plain to flipped, plainSmall to flippedSmall)) {
            val right = distance(mirror(one), other)
            val wrong = distance(one, other)
            assertTrue(right < 8 && wrong > 2 * right, "$right, and unmirrored $wrong")
        }
        // The next film is not mirrored, and gets the decoder of the device back.
        val (again, _) = look("file:///android_asset/Clip.mp4")
        assertTrue(distance(plain, again) < 8)
        assertNotEquals("ffmpeg", player.statistics().videoDecoder)
    }

    @Test
    @Ignore("The player says that it is ready, and shows nothing before somebody presses play")
    fun aFilmThatBeginsWithSoundShowsItsFirstPictureAtOnce(): Unit = runBlocking {
        player.open(Media("file:///android_asset/Disc.mpg")) // its pictures begin 15 ms after the sound
        assertTrue(player.awaitReady())
        assertNotNull(player.snapshot())
    }

    @Test
    fun aDeviceComesFirstWhereItCan(): Unit = runBlocking {
        playToTheEnd("AV1.mp4")
        val statistics = player.statistics()
        assertTrue(statistics.shownPictures > 0)
        val isOld = Build.VERSION.SDK_INT < Build.VERSION_CODES.Q // before Android had a decoder for it
        assertEquals(isOld, statistics.videoDecoder == "ffmpeg", statistics.videoDecoder)
        assertTrue(statistics.audioDecoder != "ffmpeg")
    }
}
