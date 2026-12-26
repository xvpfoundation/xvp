package com.xvpfoundation.xvp.ffmpeg

import android.content.Intent
import android.os.Build.VERSION.SDK_INT
import android.os.Build.VERSION_CODES.O_MR1
import android.os.Debug
import android.system.ErrnoException
import android.system.Os
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.XvpPlayer
import java.io.File
import java.io.IOException
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith

/** Whether a closed player gives back what the add-on took. */
@RunWith(AndroidJUnit4::class)
class AddOnLeakTest {

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext

    @Test
    fun aHundredOldFilmsLeaveNothingBehind(): Unit = runBlocking {
        val intent = Intent(context, FilmActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val activity = instrumentation.startActivitySync(intent) as FilmActivity
        usePlayers(activity, 20) // whatever the process needs only once is there now
        val before = Holdings()
        repeat(4) { usePlayers(activity, 25) }
        val after = Holdings()
        instrumentation.runOnMainSync { activity.finish() }
        Log.i("XVPTest", "Before: $before")
        Log.i("XVPTest", "After a hundred films: $after")
        // One waits for players that nobody closes, as long as the process lives.
        val ours = after.threads.filter { it.startsWith("xvp-") && it != "xvp-forgotten" }
        assertEquals(emptyList(), ours)
        assertTrue(after.threads.size <= before.threads.size + 5, "${after.threads}")
        assertTrue(after.files.size <= before.files.size + 5, "${after.files - before.files.toSet()}")
        assertTrue(after.nativeBytes < before.nativeBytes + 3_000_000, "$before, then $after")
    }

    private suspend fun usePlayers(activity: FilmActivity, count: Int) {
        repeat(count) { use(it, activity) }
        repeat(3) {
            Runtime.getRuntime().gc()
            Runtime.getRuntime().runFinalization()
            delay(500.milliseconds) // Android closes the last things on threads of its own
        }
    }

    /** Opens and closes one player, each at another moment. */
    private suspend fun use(number: Int, activity: FilmActivity) {
        lateinit var player: XvpPlayer
        instrumentation.runOnMainSync {
            player = XvpPlayer(context)
            activity.view.player = player
        }
        val film = listOf("Old.wmv", "Disc.mpg", "Studio.mkv")[number % 3]
        player.play(Media("file:///android_asset/$film"))
        when (number % 5) {
            0 -> assertTrue(player.awaitReady(), film)
            1 -> {
                assertTrue(player.awaitReady(), film)
                player.seekTo(2500.milliseconds)
                player.seekTo(500.milliseconds)
            }
            2 -> {
                assertTrue(player.awaitReady(), film)
                player.seekTo(1500.milliseconds)
                assertTrue(player.awaitReady(), film)
            }
            3 -> delay((number * 3).milliseconds)
            else -> Unit
        }
        instrumentation.runOnMainSync { activity.view.player = null }
        player.close()
        player.awaitClosed()
    }
}

/** What this process holds at this moment, as in the leak test of core. */
private class Holdings {
    /** All threads, but not those that Android and the coroutines keep for whoever comes next. */
    val threads: List<String> = File("/proc/self/task").listFiles().orEmpty().mapNotNull { task ->
        try {
            val name = File(task, "comm").readText().trim()
            name.takeUnless { "binder" in it.lowercase() || it.startsWith("Default") }
        } catch (_: IOException) {
            null // it has just ended
        }
    }

    /** All open files, but not those that Android closes when it likes. */
    val files: List<String> = File("/proc/self/fd").listFiles().orEmpty().mapNotNull { file ->
        try {
            Os.readlink(file.path).takeUnless { name -> KEPT_BY_ANDROID.any(name::contains) }
        } catch (_: ErrnoException) {
            null
        }
    }

    val nativeBytes: Long = Debug.getNativeHeapAllocatedSize()

    override fun toString() = "${threads.size} threads, ${files.size} files, $nativeBytes bytes in Rust, C and Android"

    private companion object {
        val KEPT_BY_ANDROID =
            listOf("MessageQueue", "sync_file") + if (SDK_INT < O_MR1) listOf("ashmem") else emptyList()
    }
}
