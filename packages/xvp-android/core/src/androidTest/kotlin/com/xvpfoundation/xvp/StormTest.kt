package com.xvpfoundation.xvp

import android.os.Bundle
import android.os.SystemClock
import android.view.SurfaceHolder
import android.view.View
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.net.URL
import java.util.concurrent.ConcurrentLinkedQueue
import kotlin.test.Test
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.DurationUnit
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.runner.RunWith

/**
 * Plays a stream while its servers and the network fail at random, and a viewer does whatever comes to mind.
 *
 * `lab/android/storm.mjs` makes the storm, runs this, and judges what it has seen on the display.
 */
@RunWith(AndroidJUnit4::class)
class StormTest {

    @get:Rule val stage = StageRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()

    @Test
    fun storm() {
        val arguments = InstrumentationRegistry.getArguments()
        assumeTrue("storm" in arguments.keySet())
        val storm =
            Storm(
                server = arguments.getString("storm").orEmpty(),
                path = arguments.getString("path").orEmpty(),
                isLive = arguments.getString("live") == "true",
                length = arguments.getString("seconds").orEmpty().toInt().seconds,
                random = Dice(arguments.getString("seed").orEmpty().toLong()),
                stage = stage.activity,
            )
        val seen = runBlocking { storm.run() }
        instrumentation.sendStatus(2, Bundle().apply { putString("stream", "\nXvpStorm $seen\n") })
    }
}

/** Numbers below a limit that look random and are the same in every run. */
private class Dice(seed: Long) {
    private var state = seed.toULong() * 0x9e3779b97f4a7c15u

    fun next(limit: Int): Int {
        state = state xor (state shl 13)
        state = state xor (state shr 7)
        state = state xor (state shl 17)
        return (state % limit.toULong()).toInt()
    }
}

/** One evening before the screen. */
private class Storm(
    private val server: String,
    private val path: String,
    private val isLive: Boolean,
    private val length: Duration,
    private val random: Dice,
    private val stage: StageActivity,
) {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val errors = ConcurrentLinkedQueue<String>()
    private val pictures = JSONArray()
    private val moments = JSONArray()
    private val actions = JSONArray()

    // Some servers never answer. The storm is short, so nobody waits long for them.
    private val loader = MediaLoader.System.preparing { it.copy(timeout = 3.seconds) }
    private val player = XvpPlayer(instrumentation.targetContext, loader = loader)
    private val output = player.addOutput()
    private val start = SystemClock.elapsedRealtime()

    /** How often the viewer has gone elsewhere. What was on the display before says nothing about after it. */
    @Volatile private var jumps = 0

    private val now: Long
        get() = SystemClock.elapsedRealtime() - start

    suspend fun run(): JSONObject = coroutineScope {
        val result = JSONObject()
        instrumentation.runOnMainSync {
            stage.onSurface = ::show
            show(stage.view.holder)
        }
        tell("begins")
        player.setVolume(0.05f)
        player.play(Media(server + path))
        val watchers = launch(Dispatchers.Default) {
            launch { while (isActive) note() }
            launch(Dispatchers.IO) { while (isActive) look() }
        }
        try {
            val end = now + 12_000
            while (now < end) {
                delay(200 + random.next(1500).toLong())
                actions.put(JSONArray(listOf(now, act(this))))
            }
            // The storm is over. The viewer wants to see the end.
            tell("waits")
            val problem = withContext(Dispatchers.Default) { watchTheEnd() }
            if (problem != null) result.put("problem", "$problem, ${player.state.value.status} at ${player.position()}")
            result.put("last", stage.look(WIDTH, HEIGHT).number() ?: JSONObject.NULL)
        } finally {
            watchers.cancel()
            coroutineContext.cancelChildren()
            result.put("statistics", "${player.statistics()}").put("report", player.report())
            output.close()
            player.close()
            if (withTimeoutOrNull(5.seconds) { player.awaitClosed() } == null) result.put("problem", "it does not close")
            instrumentation.runOnMainSync { stage.onSurface = {} }
        }
        val problems = JSONArray(errors.distinct())
        result.put("pictures", pictures).put("moments", moments).put("actions", actions).put("errors", problems)
    }

    private fun show(holder: SurfaceHolder?) {
        val surface = holder?.surface?.takeIf { it.isValid }
        if (surface == null) output.clearSurface() else output.setSurface(surface, stage.view.width, stage.view.height)
    }

    /** The server has no other way to know what happens here. */
    private suspend fun tell(what: String) {
        val _ = withContext(Dispatchers.IO) { URL("${server}viewer/$what").readBytes() }
    }

    /** One thing that a viewer does, and what to call it. */
    private fun act(scope: CoroutineScope): String {
        val place = random.next(1000) / 1000.0
        val choice = random.next(14)
        val range = if (isLive) player.progress().range else Duration.ZERO..length
        val at = minOf(range.start + (range.endInclusive - range.start) * place, range.endInclusive - 500.milliseconds)
        when (choice) {
            in 0..2 -> {
                jumps++
                player.seekTo(maxOf(range.start, at))
                return "seek $at"
            }
            3 -> {
                player.pause()
                return "pause"
            }
            4 -> {
                val speed = listOf(0.5f, 1.25f, 1.5f, 2f)[(place * 4).toInt()]
                player.setSpeed(speed)
                return "speed $speed"
            }
            5 -> {
                val all = player.state.value.tracks.video
                val track = all.getOrNull((place * (all.size + 1)).toInt())
                player.selectVideo(track)
                return "quality ${track?.size ?: "auto"}"
            }
            6 -> if (isLive) {
                jumps++
                player.seekToLive()
                return "go live"
            }
            7 -> {
                scope.launch {
                    runCatching { player.thumbnail(at) }.onFailure { if (isActive) errors += "thumbnail: $it" }
                }
                return "thumbnail $at"
            }
            8, 9 -> {
                val time = 100 + (1500 * place).toLong()
                scope.launch {
                    instrumentation.runOnMainSync { stage.view.visibility = View.GONE }
                    delay(time)
                    instrumentation.runOnMainSync { stage.view.visibility = View.VISIBLE }
                }
                return "away for $time ms"
            }
        }
        player.play()
        return "play"
    }

    private suspend fun watchTheEnd(): String? {
        player.setSpeed(1f)
        player.selectVideo(null)
        jumps++
        if (isLive) player.seekToLive() else player.seekTo(length - 5.seconds)
        player.play()
        if (!isLive) return if (until(25.seconds) { status == PlaybackStatus.Ended }) null else "it does not end"
        if (!until(15.seconds) { isPlaying && !isSeeking }) return "it does not play live"
        val from = player.position()
        return if (until(10.seconds) { player.position() > from + 1.5.seconds }) null else "it stands still"
    }

    private suspend fun until(patience: Duration, isSo: PlayerState.() -> Boolean): Boolean {
        val end = TimeSource.Monotonic.markNow() + patience
        while (!player.state.value.isSo()) {
            if (end.hasPassedNow()) return false
            delay(20)
        }
        return true
    }

    private suspend fun note() {
        val state = player.state.value
        val progress = player.progress()
        state.error?.let { errors += "$it" }
        val name =
            when {
                state.error != null -> "failed"
                state.status == PlaybackStatus.Ended -> "ended"
                state.isSeeking -> "seeking"
                state.isPlaying -> "playing"
                state.isWaiting -> "buffering"
                else -> "paused"
            }
        val ahead = progress.bufferedUntil - progress.position
        moments.put(JSONArray(listOf(now, progress.position.inSeconds, name, ahead.inSeconds, state.speed.toDouble())))
        delay(50)
    }

    /** Looks at the display, and keeps the number of the picture if nothing has disturbed that. */
    private suspend fun look() {
        val (jump, since) = steady() ?: return delay(20)
        val number = stage.look(WIDTH, HEIGHT).number()
        val (last, position) = steady() ?: return
        if (last != jump || position < since) return
        val zero = player.progress().startDate?.toEpochMilliseconds()
        pictures.put(
            JSONArray(
                listOf(now, position.inSeconds, number ?: JSONObject.NULL, zero ?: JSONObject.NULL, since.inSeconds)
            )
        )
    }

    /** Where the player is, if the display has to show just that. */
    private fun steady(): Pair<Int, Duration>? {
        val state = player.state.value
        val isSteady = state.isReady && !state.isSeeking && state.error == null && output.hasPicture.value
        return if (isSteady) jumps to player.position() else null
    }

    private val Duration.inSeconds: Double
        get() = toDouble(DurationUnit.SECONDS)
}

private const val WIDTH = 256
private const val HEIGHT = 144

/**
 * The number that `fault-origin.mjs` has put into the lowest twelfth of a picture: a white and a black column to compare
 * with, and then one for each bit. Null if there is none to see.
 */
private fun android.graphics.Bitmap.number(): Int? {
    fun light(column: Int): Int {
        var sum = 0
        for (x in -2..2) for (y in -2..2) sum += getPixel(column * 16 + 8 + x, 138 + y) shr 8 and 255
        return sum / 25
    }
    if (light(0) < 180 || light(1) > 70) return null
    return (0..9).sumOf { bit -> if (light(bit + 2) > 128) 1 shl bit else 0 }
}
