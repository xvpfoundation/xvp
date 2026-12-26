package com.xvpfoundation.xvp

import android.app.Application
import android.os.Build.VERSION.SDK_INT
import android.os.Build.VERSION_CODES.O_MR1
import android.os.Debug
import android.system.ErrnoException
import android.system.Os
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.io.IOException
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import leakcanary.AppWatcher
import leakcanary.DetectLeaksAfterTestSuccess
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** Whether a closed player gives everything back. */
@RunWith(AndroidJUnit4::class)
class LeakTest {

    private val stage = StageRule()

    @get:Rule
    val rules: RuleChain =
        RuleChain.outerRule(DetectLeaksAfterTestSuccess()).around(StrictRule()).around(stage)

    @BeforeTest
    fun watch() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        instrumentation.runOnMainSync {
            val app = instrumentation.targetContext.applicationContext as Application
            if (!AppWatcher.isInstalled) AppWatcher.manualInstall(app)
        }
    }

    @Test
    fun aHundredPlayersLeaveNothingBehind(): Unit = runBlocking {
        usePlayers(20) // whatever the process needs only once is there now
        val before = Holdings()
        repeat(4) { usePlayers(25) }
        val after = Holdings()
        Log.i("XVPTest", "Before: $before")
        Log.i("XVPTest", "After a hundred players: $after")
        assertEquals(emptyList(), after.threads.filter { name -> NativePlayer.Role.entries.any { it.title == name } })
        assertTrue(after.threads.size <= before.threads.size + 5, "${after.threads}")
        assertTrue(after.files.size <= before.files.size + 5, "${after.files - before.files.toSet()}")
        assertTrue(after.nativeBytes < before.nativeBytes + 3_000_000, "$before, then $after")
        assertTrue(after.bytes < before.bytes + 3_000_000, "$before, then $after")
    }

    private suspend fun usePlayers(count: Int) {
        MediaServer().use { server -> repeat(count) { use(it, server) } }
        repeat(3) {
            Runtime.getRuntime().gc()
            Runtime.getRuntime().runFinalization()
            delay(500.milliseconds) // Android closes the last things on threads of its own
        }
    }

    /** Opens and closes one player, each at another moment. */
    private suspend fun use(number: Int, server: MediaServer) {
        val player = XvpPlayer(InstrumentationRegistry.getInstrumentation().targetContext)
        val output = stage.show(player)
        val clip = Media("file:///android_asset/Clip.mp4")
        when (number % 4) {
            0 -> {
                player.play(clip)
                player.awaitReady()
                output.clearSurface()
            }
            1 -> {
                player.play(listOf(Media(server.at("stream/master.m3u8")), clip))
                player.awaitReady()
                val _ = player.thumbnail(2.seconds)
            }
            2 -> {
                player.play(clip)
                player.play(Media(server.at("Clip.mp4")))
            }
            else -> player.play(Media(server.at("stream/manifest.mpd")))
        }
        if (number % 3 == 0) delay((number * 5).milliseconds)
        player.close()
        player.awaitClosed()
        AppWatcher.objectWatcher.expectWeaklyReachable(player, "a closed player")
    }
}

/** What this process holds at this moment. */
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

    /** All open files, but not those of [KEPT_BY_ANDROID]. */
    val files: List<String> = File("/proc/self/fd").listFiles().orEmpty().mapNotNull { file ->
        try {
            Os.readlink(file.path).takeUnless { name -> KEPT_BY_ANDROID.any(name::contains) }
        } catch (_: ErrnoException) {
            null
        }
    }

    val nativeBytes: Long = Debug.getNativeHeapAllocatedSize()

    val bytes: Long = Runtime.getRuntime().run { totalMemory() - freeMemory() }

    override fun toString() =
        "${threads.size} threads, ${files.size} files, $nativeBytes bytes in Rust and Android, $bytes in Kotlin"

    private companion object {
        /**
         * What the decoders of Android close when they like. On Android 8, a decoder that goes to another surface even
         * keeps one to three pictures for ever, in shared memory. Nobody but Android can change that.
         */
        val KEPT_BY_ANDROID =
            listOf("MessageQueue", "sync_file") + if (SDK_INT < O_MR1) listOf("ashmem") else emptyList()
    }
}
