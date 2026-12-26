package com.xvpfoundation.xvp

import android.Manifest.permission.RECORD_AUDIO
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.media.audiofx.Visualizer
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.os.ParcelFileDescriptor.MODE_READ_ONLY
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assume.assumeTrue
import org.junit.runner.RunWith

/**
 * Plays the files that `apps/site/formats.bench.mjs` makes, if the run names them. A file plays when the display shows a
 * red, then a green, then a blue block, and what the device puts out has a tone of 1 kHz.
 *
 * The app of the tests plays them without the add-on, unless its library is in the folder `xvpLibraries`, too.
 */
@RunWith(AndroidJUnit4::class)
class FormatSupport {

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext

    @Test
    fun formats() {
        val files = InstrumentationRegistry.getArguments().getString("files")
        assumeTrue(files != null)
        assertNull(Native.failure)
        val device = DeviceInfo.of(context).encode()
        assertTrue(Native.decoders(device, device.size))
        val _ = shell("pm grant ${context.packageName} $RECORD_AUDIO")
        val folder = File(context.filesDir, "formats")
        for (name in checkNotNull(files).split(',')) {
            val row = play(File(folder, name))
            instrumentation.sendStatus(2, Bundle().apply { putString("stream", "\nXvpFormat $row\n") })
        }
    }

    /** Goes back and forth in each file. They are on this device, or on the `server` that the run names. */
    @Test
    fun places() {
        val arguments = InstrumentationRegistry.getArguments()
        val files = arguments.getString("files")
        assumeTrue(files != null)
        val _ = shell("pm grant ${context.packageName} $RECORD_AUDIO")
        val folder = arguments.getString("server") ?: "file://${context.filesDir}/formats"
        for (name in checkNotNull(files).split(',')) {
            val row = visit(name, "$folder/$name")
            instrumentation.sendStatus(2, Bundle().apply { putString("stream", "\nXvpFormat $row\n") })
        }
    }

    private fun startStage(): StageActivity {
        val flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION
        val intent = Intent(instrumentation.context, StageActivity::class.java).addFlags(flags)
        return instrumentation.startActivitySync(intent) as StageActivity
    }

    /** The colors of the places where it should go: blue, red and green. */
    private fun visit(name: String, uri: String): JSONObject = runBlocking {
        val player = TestPlayer()
        val activity = startStage()
        instrumentation.runOnMainSync {
            activity.onSurface = { player.engine.show(it?.surface) }
            activity.view.holder.surface?.takeIf { it.isValid }?.let(player.engine::show)
        }
        val ear = Ear()
        val found = mutableListOf<String>()
        var stage = 0
        val start = System.nanoTime()
        try {
            player.open(uri)
            for ((color, at) in listOf(0 to null, 2 to 2200, 0 to 100, 1 to 1200, 2 to 2300, 1 to 1050)) {
                val asked = System.nanoTime()
                if (at != null) player.seek(at.milliseconds)
                val before = ear.heard
                val end = asked + TimeUnit.SECONDS.toNanos(20)
                var shown: Long? = null
                while (player.now.failure == null && System.nanoTime() < end && (shown == null || ear.heard < before + 3)) {
                    if (shown == null && activity.look().block() == color) shown = System.nanoTime()
                    ear.listen()
                    delay(5.milliseconds)
                }
                found += "${shown?.let { (it - asked) / 1_000_000 } ?: "never"}/${ear.heard - before}"
                if (shown != null && ear.heard >= before + 3) stage++
            }
        } finally {
            ear.close()
            player.close()
            player.engine.awaitClosed()
            instrumentation.runOnMainSync { activity.finish() }
        }
        JSONObject()
            .put("file", name)
            .put("picture", stage == 6)
            .put("sound", stage == 6)
            .put("stage", stage)
            .put("heard", ear.heard)
            .put("seconds", (System.nanoTime() - start) / 1e9)
            .put("decoders", found.joinToString(" ") + " " + player.now.decoders.values.joinToString())
            .put("problem", player.now.failure?.toString() ?: JSONObject.NULL)
    }

    private fun play(file: File): JSONObject {
        val news = LinkedBlockingQueue<News>()
        val attributes =
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                .build()
        val player = NativePlayer(Host(context, attributes, news::put))
        val activity = startStage()
        instrumentation.runOnMainSync {
            activity.onSurface = { player.show(it?.surface) }
            activity.view.holder.surface?.takeIf { it.isValid }?.let(player::show)
        }
        val ear = Ear()
        val decoders = mutableListOf<String>()
        var problem: String? = null
        var stage = 0
        val start = System.nanoTime()
        try {
            val media = MediaFile(ParcelFileDescriptor.open(file, MODE_READ_ONLY).detachFd(), 0, file.length())
            player.send(Command.Open(Opening(item = 1, address = "file://${file.path}", file = media, plays = true)))
            var end = start + TimeUnit.SECONDS.toNanos(20)
            while (System.nanoTime() < end && (stage < 3 || !ear.hasHeard)) {
                if (stage < 3 && activity.look().block() == stage) stage++
                ear.listen()
                while (true) {
                    val next = news.poll() ?: break
                    Log.i("XVPTest", "${file.name}: ${next.toString().take(300)}")
                    if (next is News.Decoder) decoders += next.name
                    if (next is News.Failed || next is News.Declined || next is News.Mistake || next is News.Lost) {
                        problem = next.toString().take(160)
                    }
                    val isOver = next is News.Status && next.phase in listOf(News.Status.Phase.Ended, News.Status.Phase.Failed)
                    // What is on its way may still show itself.
                    if (isOver) end = minOf(end, System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(700))
                }
            }
        } finally {
            ear.close()
            player.close()
            player.awaitClosed()
            instrumentation.runOnMainSync { activity.finish() }
        }
        return JSONObject()
            .put("file", file.name)
            .put("player", "XVP")
            .put("picture", stage == 3)
            .put("sound", ear.hasHeard)
            .put("stage", stage)
            .put("heard", ear.heard)
            .put("seconds", (System.nanoTime() - start) / 1e9)
            .put("decoders", decoders.joinToString())
            .put("problem", problem ?: JSONObject.NULL)
    }

    /** The middle of the block with a color: 0 for red, 1 for green, 2 for blue. */
    private fun Bitmap.block(): Int {
        val pixel = getPixel(width / 4, height / 4)
        val (red, green, blue) = listOf(Color.red(pixel), Color.green(pixel), Color.blue(pixel))
        return when {
            red > 140 && green < 110 && blue < 110 -> 0
            green > 140 && red < 110 && blue < 110 -> 1
            blue > 140 && red < 110 && green < 110 -> 2
            else -> -1
        }
    }

    /** Hears everything that the device puts out. */
    private class Ear : AutoCloseable {
        private val visualizer =
            Visualizer(0).apply {
                captureSize = 1024
                enabled = true
            }
        private val bytes = ByteArray(1024)

        /** How often the tone was there. */
        var heard = 0
            private set

        val hasHeard: Boolean
            get() = heard >= 5

        fun listen() {
            if (visualizer.getWaveForm(bytes) != Visualizer.SUCCESS) return
            val wave = FloatArray(bytes.size) { ((bytes[it].toInt() and 0xff) - 128) / 128f }
            // The one of Android 8 says 44,100 when the device takes 48,000.
            if (setOf(visualizer.samplingRate / 1000, 48_000).any { wave.hasTone(it) }) heard++
        }

        override fun toString() =
            "${bytes.min()}..${bytes.max()} at ${visualizer.samplingRate}, ${visualizer.captureSize} bytes, " +
                "mode ${visualizer.scalingMode}"

        override fun close() = visualizer.release()
    }

    /** Without this, a silent file could be the fault of the ear. */
    @Test
    fun theEarHearsTheDevice() {
        val _ = shell("pm grant ${context.packageName} $RECORD_AUDIO")
        val wave = ShortArray(48_000) { (8000 * sin(2 * PI * 1000 * it / 48_000)).toInt().toShort() }
        val track =
            AudioTrack.Builder()
                .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build())
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setSampleRate(48_000)
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                        .build()
                )
                .setTransferMode(AudioTrack.MODE_STATIC)
                .setBufferSizeInBytes(wave.size * 2)
                .build()
        val ear = Ear()
        assertEquals(wave.size, track.write(wave, 0, wave.size))
        track.play()
        repeat(40) {
            Thread.sleep(20)
            ear.listen()
        }
        val description = "$ear"
        Log.i("XVPTest", "heard ${ear.heard} times, $description")
        track.release()
        ear.close()
        assertTrue(ear.hasHeard, description)
    }

    @Test
    fun onlyTheToneCounts() {
        fun wave(pitch: Int, level: Float) = FloatArray(1024) { level * sin(2 * PI * pitch * it / 48_000).toFloat() }
        assertTrue(wave(1000, 0.1f).hasTone(48_000))
        assertFalse(wave(440, 0.1f).hasTone(48_000))
        assertFalse(wave(1000, 0.001f).hasTone(48_000))
    }

    private companion object {
        /** Whether it is louder than -50 dB, and at least half of its energy is at 1 kHz. */
        fun FloatArray.hasTone(rate: Int): Boolean {
            val step = 2 * PI * 1000 / rate
            var real = 0.0
            var imaginary = 0.0
            var energy = 0.0
            forEachIndexed { index, sample ->
                real += sample * cos(step * index)
                imaginary -= sample * sin(step * index)
                energy += sample.toDouble() * sample
            }
            return energy / size > 1e-5 && 2 * (real * real + imaginary * imaginary) / (size * energy) > 0.5
        }
    }
}
