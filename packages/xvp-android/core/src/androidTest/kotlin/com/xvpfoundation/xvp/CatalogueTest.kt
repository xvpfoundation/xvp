package com.xvpfoundation.xvp

import android.Manifest.permission.RECORD_AUDIO
import android.graphics.Bitmap
import android.media.audiofx.Visualizer
import android.os.Bundle
import android.view.SurfaceHolder
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.net.URL
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.math.abs
import kotlin.test.Test
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.runner.RunWith

/**
 * Plays the titles of the lab, as an app would, if the run names them. It believes nothing that the player says: it
 * looks at the display, where most titles carry their own time, and listens to what the device puts out.
 *
 * `lab/android/catalogue.py` runs it and says what the results mean.
 */
@RunWith(AndroidJUnit4::class)
class CatalogueTest {

    @get:Rule val stage = StageRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()

    @Test
    fun catalogue() {
        val arguments = InstrumentationRegistry.getArguments()
        val names = arguments.getString("titles")?.split(',')
        assumeTrue(names != null)
        val _ = shell("pm grant ${instrumentation.targetContext.packageName} $RECORD_AUDIO")
        val answer = JSONObject(URL("$LAB/api/cases").readText())
        val titles = listOf("cases", "demos").map(answer::getJSONArray)
            .flatMap { list -> (0 until list.length()).map(list::getJSONObject) }
            .associateBy { it.getString("id") }
        val preferences = PlaybackPreferences(prefersSoftware = arguments.getString("software") == "true")
        var bad = 0
        for (name in checkNotNull(names)) {
            val row = runBlocking { Screening(titles.getValue(name), stage.activity, preferences).run() }
            if (row.getString("verdict") == "FAILS") bad++
            instrumentation.sendStatus(2, Bundle().apply { putString("stream", "\nXvpTitle $row\n") })
        }
        assertTrue(bad == 0, "$bad of ${names.size} fail")
    }
}

private const val LAB = "http://127.0.0.1:5185"

/** Something is not as it should be. */
private class Wrong(message: String) : Exception(message)

/** One title from its first picture to its end. */
private class Screening(private val title: JSONObject, private val stage: StageActivity, preferences: PlaybackPreferences) {
    private val id = title.getString("id")
    private val expect = title.optString("expect", "play")
    private val hasVideo = title.getString("video") != "none"
    private val hasAudio = title.getString("audio") != "none"
    private val isLive = title.optBoolean("live")
    private val isTurned = id == "rotated"
    private val isStamped = title.optBoolean("stamped") || isTurned

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val events = CopyOnWriteArrayList<PlayerEvent>()
    private val player = XvpPlayer(instrumentation.targetContext, preferences, onEvent = events::add)
    private val output = player.addOutput()
    private val ear = Ear()
    private val row = JSONObject().put("id", id)
    private var step = "open"

    /** For how long pictures were late, because the computer had no time for the decoder of an emulator. */
    private var late = Duration.ZERO

    suspend fun run(): JSONObject {
        instrumentation.runOnMainSync {
            stage.onSurface = ::show
            show(stage.view.holder)
        }
        val start = TimeSource.Monotonic.markNow()
        try {
            row.put("verdict", watch())
        } catch (wrong: Wrong) {
            row.put("verdict", "FAILS").put("step", step).put("why", wrong.message)
            row.put("state", "${player.state.value.status} at ${player.position()} of ${player.state.value.duration}")
        } finally {
            val statistics = player.statistics()
            row.put("video", statistics.videoDecoder).put("audio", statistics.audioDecoder)
            row.put("shown", statistics.shownPictures).put("dropped", statistics.droppedPictures)
            row.put("stalls", statistics.stallCount).put("took", start.elapsedNow().inWholeMilliseconds)
            ear.close()
            output.close()
            player.close()
            player.awaitClosed()
            instrumentation.runOnMainSync { stage.onSurface = {} }
        }
        return row
    }

    private fun show(holder: SurfaceHolder?) {
        val surface = holder?.surface?.takeIf { it.isValid }
        if (surface == null) output.clearSurface() else output.setSurface(surface, stage.view.width, stage.view.height)
    }

    private suspend fun watch(): String {
        val address = LAB + title.getString("path")
        val media =
            if (title.getString("container") != "M3U") Media(address)
            else MediaInspector(instrumentation.targetContext).playlist(address).first()
        val open = TimeSource.Monotonic.markNow()
        player.open(media)
        val isReady = until(25.seconds, listens = false) { isReady || error != null }
        player.state.value.error?.let { return refused(it) }
        if (!isReady) throw Wrong("not ready after 25 s")
        row.put("ready", open.elapsedNow().inWholeMilliseconds)
        if (expect == "reject") throw Wrong("it should not play")

        val tracks = player.state.value.tracks
        val missing = tracks.unsupported.map { it.mimeType.orEmpty() }
        row.put("missing", JSONArray(missing))
        if (hasVideo && player.state.value.videoSize == null) throw Wrong("no pictures, but $missing cannot be played")
        checkShape()
        if (hasVideo && !isLive && expect != "recover") look("the first picture", at = Duration.ZERO)
        val words = tracks.subtitles.firstOrNull()
        if (words != null) player.selectSubtitles(words)

        step = "play"
        player.play()
        play(if (id == "one-fps") 1300.milliseconds else 800.milliseconds)
        if (expect == "recover") reconnect()
        val hears = hasAudio && expect != "mute" && missing.none { it.startsWith("audio/") }
        if (words != null) read()
        if (id == "audio-tracks") changeLanguage(tracks)
        if (hears && !isLive) {
            step = "sound"
            if (!until(4.seconds) { ear.heard >= 3 }) throw Wrong("nothing to hear, ${ear.heard}")
        }
        if (!isLive && expect != "recover") {
            seek()
            if (hasVideo && isStamped && expect == "play" || expect == "probe") makeSmallPicture()
            end()
        }
        step = "sound"
        if (!hears && ear.heard > 0) throw Wrong("there is something to hear")
        if (hears && ear.heard < 3) throw Wrong("nothing to hear, ${ear.heard}")
        if (late > Duration.ZERO) row.put("late", late.inWholeMilliseconds)
        return when {
            expect == "freeze" || expect == "mute" -> "control"
            missing.any { it.startsWith("audio/") } -> "silent"
            missing.any { it.startsWith("video/") } -> "blind"
            else -> "plays"
        }
    }

    private suspend fun refused(error: XvpException): String {
        row.put("error", error.toString().take(200))
        val isRight =
            when (id) {
                "missing" -> error is XvpException.Http && error.status == 404
                "truncated", "garbage" -> error is XvpException.Unsupported || error is XvpException.Damaged
                "oversize" -> error is XvpException.Unsupported
                else -> error is XvpException.Unsupported
            }
        if (!isRight) throw Wrong("$error")
        delay(100) // nothing may come after it
        if (player.state.value.error == null || ear.heard > 0) throw Wrong("it goes on after $error")
        if (error is XvpException.Unsupported) row.put("missing", JSONArray(error.missing))
        return if (expect == "reject") "rejected" else "unsupported"
    }

    /** The size of the pictures as they have to be shown. */
    private fun checkShape() {
        step = "shape"
        val size = player.state.value.videoSize
        if (!hasVideo) {
            if (size != null) throw Wrong("there are no pictures, but their size is $size")
            return
        }
        val video = title.optJSONArray("streams")?.let { all -> (0 until all.length()).map(all::getJSONObject) }
            ?.firstOrNull { it.getString("codec_type") == "video" } ?: return
        val shape = checkNotNull(size).width.toFloat() / size.height
        val wanted =
            when (id) {
                "rotated" -> 270f / 480
                "anamorphic" -> 640f / 270
                // Old television has pixels that are not square.
                "archive", "pal", "mxf-mpeg2video-pcm_s16le", "dvr", "dvd-lpcm", "bluray-lpcm" -> return
                else -> video.getInt("width").toFloat() / video.getInt("height")
            }
        if (abs(shape / wanted - 1) > 0.03) throw Wrong("$size instead of a shape of $wanted")
    }

    /** Lets it play for [time], and looks whether the pictures go on with it. */
    private suspend fun play(time: Duration) {
        if (!until(8.seconds) { isPlaying }) throw Wrong("it does not begin")
        val from = player.position()
        val first = if (hasVideo) look("while it plays") else null
        if (!until(8.seconds) { player.position() >= from + time }) throw Wrong("it stands at ${player.position()}")
        val last = if (hasVideo) look("after $time") else return
        checkNotNull(first)
        val change = first.changeTo(last)
        when {
            expect == "freeze" -> if (change > 4) throw Wrong("a still picture changes, by $change")
            isStamped -> if (last.stamp(isTurned) <= first.stamp(isTurned)) throw Wrong("the pictures stand still")
            change < 1 -> throw Wrong("the pictures stand still, $change")
        }
    }

    private suspend fun seek() {
        step = "seek"
        val range = player.progress().range
        row.put("start", range.start.inWholeMilliseconds).put("end", range.endInclusive.inWholeMilliseconds)
        val length = title.optDouble("duration").takeIf { it > 0 }
        val found = (range.endInclusive - range.start).inWholeMilliseconds / 1000.0
        if (length != null && id != "nonzero-start" && abs(found - length) > 0.35) {
            throw Wrong("$found s long instead of $length s")
        }
        player.pause()
        val place = range.start + if (id == "one-fps") 3.seconds else 3375.milliseconds
        val start = TimeSource.Monotonic.markNow()
        player.seekTo(place)
        if (!until(8.seconds, listens = false) { isReady && !isSeeking }) throw Wrong("it does not arrive")
        row.put("seek", start.elapsedNow().inWholeMilliseconds)
        val landed = player.position()
        if ((landed - place).absoluteValue > 20.milliseconds) throw Wrong("at $landed instead of $place")
        if (hasVideo) look("after a seek", at = place - range.start)
        step = "resume"
        player.play()
        if (!until(8.seconds) { player.position() >= place + 400.milliseconds }) throw Wrong("it stands still")
        if (hasVideo) look("after the seek and some playback")
    }

    private suspend fun end() {
        step = "end"
        val range = player.progress().range
        player.seekTo(range.endInclusive - 700.milliseconds)
        if (!until(8.seconds) { status == PlaybackStatus.Ended }) throw Wrong("it does not end")
        val last = player.position()
        if ((last - range.endInclusive).absoluteValue > 150.milliseconds) {
            throw Wrong("it ends at $last instead of ${range.endInclusive}")
        }
        // And from the end back into it, as after "replay".
        player.seekTo(range.start + 1.seconds)
        if (!until(8.seconds) { isPlaying && player.position() >= range.start + 1300.milliseconds }) {
            throw Wrong("it does not go on after the end")
        }
        if (hasVideo) look("after the end and back")
    }

    /** The server stops in the middle. */
    private suspend fun reconnect() {
        step = "reconnect"
        val start = TimeSource.Monotonic.markNow()
        val isBack = until(45.seconds) { isPlaying && player.statistics().reconnectCount > 0 }
        if (!isBack) throw Wrong("${player.statistics()}")
        row.put("reconnect", start.elapsedNow().inWholeMilliseconds)
        play(1.seconds)
    }

    private suspend fun read() {
        step = "subtitles"
        val cues = withTimeoutOrNull(7.seconds) { player.cues.first { it.isNotEmpty() } }
        row.put("words", cues?.joinToString { it.text } ?: throw Wrong("no words"))
    }

    private suspend fun changeLanguage(tracks: Tracks) {
        step = "language"
        if (tracks.audio.size != 2) throw Wrong("${tracks.audio}")
        val other = tracks.audio.first { it != tracks.currentAudio }
        player.selectAudio(other)
        if (!until(3.seconds) { this.tracks.currentAudio == other && isPlaying }) throw Wrong("it stays as it was")
        val from = player.position()
        val before = ear.heard
        if (!until(3.seconds) { player.position() >= from + 400.milliseconds }) throw Wrong("it stands still")
        if (ear.heard < before + 3) throw Wrong("the other language cannot be heard")
    }

    private suspend fun makeSmallPicture() {
        step = "small picture"
        val place = 2125.milliseconds
        val start = TimeSource.Monotonic.markNow()
        val picture = withTimeoutOrNull(5.seconds) { player.thumbnail(player.progress().range.start + place) }
        row.put("small", start.elapsedNow().inWholeMilliseconds)
        // It may be the picture where decoding can begin, so its time is only a hint.
        if (picture == null) row.put("note", "no small picture") else row.put("smallStamp", picture.stamp(isTurned))
    }

    /** The display. If the pictures carry their time, it has to be [at], or where the player says that it is. */
    @IgnorableReturnValue
    private suspend fun look(moment: String, at: Duration? = null): Bitmap {
        val start = player.progress().range.start
        val begin = TimeSource.Monotonic.markNow()
        while (true) {
            val before = at ?: (player.position() - start)
            val picture = stage.look(LOOK_WIDTH, LOOK_HEIGHT)
            val after = at ?: (player.position() - start)
            if (!isStamped || expect == "freeze") return picture
            val shown = STAMP * picture.stamp(isTurned)
            // It carries the time of a quarter of a second, and the display is some pictures behind the clock.
            val lateness = if (at == null) 150.milliseconds else Duration.ZERO
            val isRight =
                if (id == "one-fps") shown <= after && shown > before - 1.seconds - lateness
                else shown <= after + 20.milliseconds && shown + STAMP > before - lateness
            val waited = begin.elapsedNow()
            if (isRight) {
                if (waited > 300.milliseconds) late += waited
                return picture
            }
            // One that is late can still come. One that comes too early is wrong, unless a jump is not over yet.
            val isEarly = at == null && shown > after + 20.milliseconds
            if (isEarly || waited > 2.seconds) {
                throw Wrong("$moment shows the time $shown at $before to $after")
            }
        }
    }

    /** Waits for something, and listens meanwhile. */
    private suspend fun until(patience: Duration, listens: Boolean = true, isSo: PlayerState.() -> Boolean): Boolean {
        val end = TimeSource.Monotonic.markNow() + patience
        while (true) {
            val state = player.state.value
            if (state.isSo()) return true
            if (state.status is PlaybackStatus.Failed && step != "open") throw Wrong("${state.error}")
            if (end.hasPassedNow()) return false
            if (listens) ear.listen()
            delay(15)
        }
    }

    private companion object {
        val STAMP = 250.milliseconds
        const val LOOK_WIDTH = 256
        const val LOOK_HEIGHT = 144
    }
}

/** Hears whether the device puts out anything but silence. */
private class Ear : AutoCloseable {
    private val visualizer =
        Visualizer(0).apply {
            captureSize = 1024
            enabled = true
        }
    private val bytes = ByteArray(1024)

    /** How often there was something. */
    var heard = 0
        private set

    fun listen() {
        if (visualizer.getWaveForm(bytes) != Visualizer.SUCCESS) return
        if (bytes.any { abs((it.toInt() and 0xff) - 128) > 2 }) heard++
    }

    override fun close() = visualizer.release()
}

/** How different the two are for each pixel, from 0 to 255. */
private fun Bitmap.changeTo(other: Bitmap): Int {
    var sum = 0
    for (y in 1..<100 step 3) for (x in 1..<100 step 3) sum += abs(light(x, y) - other.light(x, y))
    return sum / (33 * 33)
}

/** The time that a picture carries at its top left: five cells for the bits of a number, the smallest first. */
private fun Bitmap.stamp(isTurned: Boolean): Int =
    (0..4).sumOf { bit ->
        var light = 0
        for (x in 1..4) {
            for (y in 1..4) {
                val column = 5 * bit + x
                light += if (isTurned) light(y * 2, 100 - column) else light(column, y * 2)
            }
        }
        if (light > 96 * 16) 1 shl bit else 0
    }

/** How bright it is there, in percent from the left and from the top. */
private fun Bitmap.light(x: Int, y: Int): Int {
    val color = getPixel(x * width / 100, y * height / 100)
    return (77 * (color shr 16 and 255) + 150 * (color shr 8 and 255) + 29 * (color and 255)) shr 8
}
