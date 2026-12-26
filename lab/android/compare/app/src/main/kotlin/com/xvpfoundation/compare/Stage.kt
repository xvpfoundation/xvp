package com.xvpfoundation.compare

import android.app.Activity
import android.graphics.Color
import android.os.Bundle
import android.util.Log
import android.view.ViewGroup
import android.widget.FrameLayout
import java.util.concurrent.CountDownLatch
import kotlin.concurrent.thread

/**
 * Does the steps that the runner on the computer names, and writes to the log when each was done. The runner measures
 * all else from outside. All times are those of the monotonic clock, which the display uses too.
 */
class Stage : Activity() {
    private lateinit var place: ViewGroup
    private lateinit var eye: Eye
    private var player: Contestant? = null
    private var hasBegun = false

    /** When the last command began. */
    private var command = 0L

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        place = FrameLayout(this)
        place.setBackgroundColor(Color.BLACK)
        setContentView(place)
        eye = Eye(this)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus || hasBegun) return
        hasBegun = true
        thread(name = "steps") {
            try {
                Thread.sleep(CALM) // the window has just been opened
                intent.getStringExtra("steps").orEmpty().split(';').forEach { step(it.trim().split(' ')) }
                say("done", "\"words\":\"${words()}\"")
            } catch (error: IllegalStateException) {
                say("failed", "\"why\":\"${error.message}\",\"words\":\"${words()}\"")
            }
        }
    }

    private fun words(): String {
        var words = ""
        onMain { words = player?.words().orEmpty().replace('"', '\'').replace('\n', ' ') }
        return words
    }

    private fun step(words: List<String>) {
        fun number(index: Int) = words[index].toInt()
        when (val name = words[0]) {
            "play" -> {
                val addresses = intent.getStringExtra("addresses").orEmpty().split(' ')
                player = casting(this, intent.getStringExtra("setup").orEmpty())
                command(name) { player?.play(place, addresses) }
            }
            "pause" -> command(name) { player?.pause() }
            "resume" -> command(name) { player?.resume() }
            "next" -> command(name) { player?.next() }
            "seek" -> command(name) { player?.seekTo(words[1].toLong()) }
            // film, first and last number, seconds
            "see" -> see(name, number(4)) { it.film == number(1) && it.number in number(2)..number(3) }
            // seconds. Something newer than what was seen last
            "moves" -> seen?.let { last ->
                see(name, number(1)) { it.film != last.film || it.number > last.number }
            }
            "look" -> see(name, 1) { true }
            "wait" -> Thread.sleep(words[1].toLong())
            "mark" -> say(name, "\"name\":\"${words[1]}\"")
            else -> error("No step has the name $name")
        }
    }

    private var seen: Picture? = null

    /** When the last new picture came, and the one before it. */
    private var seenAt = 0L
    private var seenBefore = 0L

    private inline fun see(step: String, seconds: Int, isIt: (Picture) -> Boolean) {
        val end = System.nanoTime() + seconds * 1_000_000_000L
        while (true) {
            val picture = eye.look()
            val now = System.nanoTime()
            if (picture != null && (picture.number != seen?.number || picture.film != seen?.film)) {
                seenBefore = seenAt
                seenAt = now
            }
            val last = seen
            if (picture != null) seen = picture
            if (picture != null && isIt(picture)) {
                val since = if (seenBefore == 0L) null else milliseconds(seenAt - seenBefore)
                val what = "\"number\":${picture.number},\"film\":${picture.film},\"quality\":${picture.quality}"
                val under = milliseconds(eye.firstAt - command)
                return say(step, "$what,\"ms\":${milliseconds(now - command)},\"since\":$since,\"under\":$under", now)
            }
            check(now < end) { "$step: not seen, but ${last?.run { "picture $number of film $film" }}" }
            Thread.sleep(PAUSE)
        }
    }

    private fun command(name: String, action: () -> Unit) {
        onMain {
            command = System.nanoTime()
            action()
        }
        say(name, "\"took\":${milliseconds(System.nanoTime() - command)}", command)
    }

    private fun onMain(action: () -> Unit) {
        val done = CountDownLatch(1)
        runOnUiThread {
            action()
            done.countDown()
        }
        done.await()
    }

    private fun say(step: String, more: String, at: Long = System.nanoTime()) {
        Log.i("XvpCompare", "{\"step\":\"$step\",\"at\":$at,$more}")
    }

    private fun milliseconds(nanoseconds: Long) = nanoseconds / 100_000 / 10.0

    private companion object {
        /** In milliseconds. */
        const val CALM = 1500L
        const val PAUSE = 4L
    }
}
