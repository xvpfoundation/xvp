package com.xvpfoundation.xvp

import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.media.AudioAttributes
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.math.abs
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith

/** The player in Rust, with real decoders, a real sound device and a real display. */
@RunWith(AndroidJUnit4::class)
class NativePlayerTest {

    @get:Rule val strict = StrictRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val news = LinkedBlockingQueue<News>()
    private lateinit var activity: StageActivity
    private lateinit var player: NativePlayer

    @BeforeTest
    fun open() {
        assertNull(Native.failure)
        if (!isKnown) {
            val message = DeviceInfo.of(context).encode()
            assertTrue(Native.decoders(message, message.size))
            isKnown = true
        }
        val attributes =
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                .build()
        player = NativePlayer(Host(context, attributes) {
            Log.i("XVPTest", it.toString().take(300))
            news.put(it)
        })
        val flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION // the tests look at the display
        val intent = Intent(instrumentation.context, StageActivity::class.java).addFlags(flags)
        activity = instrumentation.startActivitySync(intent) as StageActivity
        instrumentation.runOnMainSync {
            activity.onSurface = { player.show(it?.surface) }
            activity.view.holder.surface?.takeIf { it.isValid }?.let(player::show)
        }
    }

    @AfterTest
    fun close() {
        player.close()
        player.awaitClosed()
        instrumentation.runOnMainSync { activity.finish() }
    }

    private fun clip(name: String): MediaFile =
        instrumentation.context.assets.openFd(name).use {
            MediaFile(it.parcelFileDescriptor.detachFd(), it.startOffset, it.length)
        }

    @IgnorableReturnValue
    private inline fun <reified T : News> await(patience: Duration = 10.seconds, isRight: (T) -> Boolean = { true }): T {
        val end = System.nanoTime().nanoseconds + patience
        while (true) {
            val left = end - System.nanoTime().nanoseconds
            val next = news.poll(left.inWholeMilliseconds, TimeUnit.MILLISECONDS)
            if (next is T && isRight(next)) return next
            assertNotNull(next, "no ${T::class.simpleName}")
        }
    }

    private fun position(number: Int): Duration = player.position(number).nanoseconds

    @Test
    fun aFilmPlaysFromItsBeginningToItsEnd() {
        val opening = Opening(item = 1, address = "asset:///Clip.mp4", file = clip("Clip.mp4"), plays = true)
        player.send(Command.Open(opening))
        await<News.Status> { it.phase == News.Status.Phase.Playing }
        await<News.Ready> { it.number == 1 }
        val _ = activity.look()
        follow(1, 2.5.seconds)
        await<News.Status> { it.phase == News.Status.Phase.Ended }
    }

    /**
     * The position never goes back and never jumps ahead. It can wait for the sound, which stops now and then in an
     * emulator that has little time.
     */
    private fun follow(number: Int, duration: Duration) {
        // The sound begins, and the pictures hear of it. If the system is busy, that takes a moment.
        val still = position(number)
        val isMoving = (1..1000).any {
            Thread.sleep(5)
            position(number) > still
        }
        assertTrue(isMoving, "It stays at $still")
        val start = System.nanoTime().nanoseconds
        val first = position(number)
        var (asked, last) = start to first
        while (asked < start + duration) {
            Thread.sleep(10)
            val now = System.nanoTime().nanoseconds
            val here = position(number)
            // This thread can have to wait between any two lines. No more time than this went by.
            val (step, time) = here - last to System.nanoTime().nanoseconds - asked
            assertTrue(step >= Duration.ZERO, "$step back at $last")
            // It goes a bit faster if the sound is ahead.
            assertTrue(step <= time * 1.2 + 12.milliseconds, "$step within $time at $last")
            asked = now
            last = here
        }
        val (passed, time) = last - first to asked - start
        Log.i("XVPTest", "$passed went by within $time")
        assertTrue(passed >= time * 0.6, "$passed within $time")
    }

    @Test
    fun aSeekGoesToItsPlace() {
        val opening = Opening(item = 1, address = "asset:///Clip.mp4", file = clip("Clip.mp4"))
        player.send(Command.Open(opening))
        await<News.Ready> { it.number == 1 }
        player.send(Command.Seek(2, 2.seconds))
        await<News.Ready> { it.number == 2 }
        assertEquals(2.seconds, position(2))
    }

    @Test
    fun aSmallPictureShowsWhatIsThere() {
        val opening = Opening(item = 1, address = "asset:///Clip.mp4", file = clip("Clip.mp4"))
        player.send(Command.Open(opening))
        await<News.Ready> { it.number == 1 }
        for ((number, second) in listOf(2 to 1, 3 to 3, 4 to 2)) {
            val place = second.seconds
            val start = System.nanoTime()
            player.send(Command.Preview(number, place, size = 160))
            val answer = await<News.Preview> { it.number == number }
            Log.i("XVPTest", "a small picture after ${(System.nanoTime() - start).nanoseconds}")
            val small = assertIs<News.Preview.Pixels>(answer.picture)
            assertEquals(160 to 90, small.width to small.height)
            player.send(Command.Seek(number, place))
            await<News.Ready> { it.number == number }
            // Android can still fade its starting window out over the first of them.
            val near = small.distanceTo(activity.lookFor(160, 90) { small.distanceTo(it) < 15 })
            player.send(Command.Seek(number + 10, place + 500.milliseconds))
            await<News.Ready> { it.number == number + 10 }
            val far = small.distanceTo(activity.look(160, 90))
            Log.i("XVPTest", "at $place the colors differ by $near, and by $far a bit later")
            assertTrue(near * 2 < far, "at $place")
        }
        player.send(Command.Preview(5, null))
    }

    /**
     * How much the colors differ, from 0 to 255. It is never 0, because the system and this library calculate them in
     * different ways.
     */
    private fun News.Preview.Pixels.distanceTo(other: Bitmap): Double {
        val colors =
            IntArray(width * height) { at ->
                val (red, green, blue) = List(3) { pixels[at * 4 + it].toInt() and 0xff }
                Color.rgb(red, green, blue)
            }
        return Bitmap.createBitmap(colors, width, height, Bitmap.Config.ARGB_8888).distanceTo(other)
    }

    private fun Bitmap.distanceTo(other: Bitmap): Double {
        val (first, second) =
            listOf(this, other).map { bitmap ->
                IntArray(width * height).also { bitmap.getPixels(it, 0, width, 0, 0, width, height) }
            }
        val distance =
            first.zip(second).sumOf { (one, two) ->
                abs(Color.red(one) - Color.red(two)) +
                    abs(Color.green(one) - Color.green(two)) +
                    abs(Color.blue(one) - Color.blue(two))
            }
        return distance / (3.0 * first.size)
    }

    /** XVP decodes and paints this one itself, with pictures that come in another order than they are shown. */
    @Test
    fun anOldFilmLooksLikeANewOne() {
        // From one place to the next, at least one picture between two others is there.
        val places = List(8) { 500.milliseconds + 375.milliseconds * it }
        // The last one shows that a decoder of the device can use the surface again.
        val films = mutableListOf<List<Bitmap>>()
        for ((index, name) in listOf("Clip.mp4", "Old.avi", "Clip.mp4").withIndex()) {
            val item = index + 1
            player.send(Command.Open(Opening(item, address = "asset:///$name", file = clip(name))))
            if (name == "Old.avi") {
                await<News.Decoder> { it.lane == Lane.Picture && it.name == "xvp" }
            }
            await<News.Ready> { it.item == item }
            films +=
                places.mapIndexed { at, place ->
                    val number = item * 100 + at
                    player.send(Command.Seek(number, place))
                    await<News.Ready> { it.number == number }
                    val first = films.firstOrNull()?.get(at)
                    var before: Bitmap? = null
                    activity.lookFor(160, 90) { look ->
                        // Android fades its starting window out over the first picture. So that one has to stand still.
                        val isStill = before?.let { look.distanceTo(it) < 1 } == true
                        before = look
                        if (first == null) isStill else look.distanceTo(first) < 10
                    }
                }
        }
        val (new, old, again) = films
        for ((at, picture) in old.withIndex()) {
            val distances = new.map { picture.distanceTo(it) }
            Log.i("XVPTest", "at ${places[at]} the colors differ by ${distances.map(Double::toInt)}")
            assertEquals(at, distances.withIndex().minBy { it.value }.index)
            assertTrue(distances[at] < 10, "${distances[at]}")
            assertTrue(again[at].distanceTo(new[at]) < 1, "$at")
        }
    }

    @Test
    fun anOldFilmPlaysToItsEnd() {
        player.send(Command.Open(Opening(item = 1, address = "asset:///Old.avi", file = clip("Old.avi"), plays = true)))
        await<News.Status> { it.phase == News.Status.Phase.Ended }
        val (shown, dropped) = assertNotNull(player.statistics()).takeLast(3)
        Log.i("XVPTest", "$shown pictures, $dropped came too late")
        assertTrue(shown > 85, "$shown and $dropped")
    }

    @Test
    fun thePlayerCountsWhatHappens() {
        val opening = Opening(item = 1, address = "asset:///Clip.mp4", file = clip("Clip.mp4"), plays = true)
        player.send(Command.Open(opening))
        await<News.Status> { it.phase == News.Status.Phase.Ended }
        Thread.sleep(300)
        val progress = assertNotNull(player.progress())
        assertEquals(Native.UNKNOWN, progress[0])
        assertEquals(3, progress.size, "one part without a hole")
        assertEquals(Duration.ZERO, progress[1].nanoseconds)
        assertTrue(progress[2].nanoseconds > 3900.milliseconds)
        val (stalls, waited, _, kept) = assertNotNull(player.statistics())
        assertEquals(0 to 0L, stalls.toInt() to waited)
        assertTrue(kept > 0)
        val (shown, dropped, ran) = assertNotNull(player.statistics()).takeLast(3)
        Log.i("XVPTest", "$shown pictures, $dropped came too late, in ${ran.nanoseconds}")
        assertTrue(ran.nanoseconds > 3700.milliseconds, "${ran.nanoseconds}")
        assertTrue(shown + dropped > 90, "$shown and $dropped")
        assertTrue(dropped < 10, "$dropped")
    }

    @Test
    fun aListNamesItsChannels() {
        val address = "https://example.com/tv/list.m3u".encodeToByteArray()
        val text = "#EXTM3U\n#EXTINF:-1,Nachrichten 📺\nnews.m3u8\n".encodeToByteArray()
        val list = assertNotNull(Native.playlist(text, text.size, address, address.size))
        assertEquals(listOf("https://example.com/tv/news.m3u8" to "Nachrichten 📺"), decodeList(list))
        assertNull(Native.playlist(byteArrayOf(0), 1, address, address.size))
    }

    @Test
    fun theDeviceSaysWhatItPlays() {
        fun plays(type: String) = type.encodeToByteArray().let { Native.plays(it, it.size) }
        assertTrue(plays("video/mp4"))
        assertTrue(plays("video/mp4; codecs=\"avc1.64001F, mp4a.40.2\""))
        assertFalse(plays("video/mp4; codecs=\"nope\""))
        assertFalse(plays("text/html"))
    }

    private companion object {
        var isKnown = false
    }
}
