package com.xvpfoundation.xvp.downloads

import android.Manifest
import android.accessibilityservice.AccessibilityService
import android.app.Activity
import android.app.Notification
import android.app.NotificationManager
import android.app.job.JobScheduler
import android.content.Intent
import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.downloads.DownloadStatus.Done
import com.xvpfoundation.xvp.downloads.DownloadStatus.Paused
import com.xvpfoundation.xvp.downloads.DownloadStatus.Running
import com.xvpfoundation.xvp.downloads.DownloadStatus.Waiting
import java.io.FileInputStream
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assume.assumeTrue
import org.junit.runner.RunWith

/** Android goes on with a download when nobody sees the app: with a job, or with a service before Android 14. */
@RunWith(AndroidJUnit4::class)
class UnseenTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val app = instrumentation.targetContext.applicationContext as FilmApp
    private val downloads = app.downloads
    private val media = Media("${AssetServer.ADDRESS}Clip.mp4", id = "clip", title = "Night Signal")
    private val isNew = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE
    private var activity: Activity? = null

    /** Opens when the server answers. */
    private val gate = CompletableDeferred<Unit>()

    @BeforeTest
    fun prepare() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            instrumentation.uiAutomation.grantRuntimePermission(app.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }
        app.server.onRequest = { gate.await() }
        openTheApp()
    }

    @AfterTest
    fun leave(): Unit = runBlocking {
        val _ = gate.complete(Unit)
        downloads.remove(media.id)
        instrumentation.runOnMainSync { activity?.finish() }
        await("the end of everything") { notification() == null && jobs() == 0 }
    }

    private fun openTheApp() {
        val intent = Intent(app, FilmActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        activity = instrumentation.startActivitySync(intent)
    }

    private fun leaveTheApp(): Unit = runBlocking {
        assertTrue(instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME))
        await("the way out of the app") { activity?.hasWindowFocus() == false }
    }

    private fun notification(): Notification? =
        app.getSystemService(NotificationManager::class.java)
            .activeNotifications
            .find { it.id == DownloadNotification.ID }
            ?.notification

    private fun jobs(): Int = app.getSystemService(JobScheduler::class.java).allPendingJobs.size

    private suspend fun await(what: String, isThere: () -> Boolean) {
        val end = TimeSource.Monotonic.markNow() + 30.seconds
        while (!isThere()) {
            check(end.hasNotPassedNow()) { "$what never came: ${downloads.items.value}, ${jobs()} jobs" }
            delay(50.milliseconds)
        }
    }

    private suspend fun awaitStatus(status: DownloadStatus) {
        val _ = withTimeout(30.seconds) { downloads.items.first { it.singleOrNull()?.status == status } }
    }

    @Test
    fun aDownloadGoesOnWithoutTheApp(): Unit = runBlocking {
        downloads.add(media, DownloadOptions(needsUnmetered = false))
        awaitStatus(Running)
        await("the notification") { notification() != null }
        assertEquals("Night Signal", notification()?.extras?.getCharSequence(Notification.EXTRA_TITLE)?.toString())
        assertEquals(if (isNew) 1 else 0, jobs())
        leaveTheApp()
        delay(3.seconds)
        assertEquals(Running, downloads.items.value.single().status)
        val _ = gate.complete(Unit)
        awaitStatus(Done)
        await("the end of the notification") { notification() == null && jobs() == 0 }
    }

    @Test
    fun aNetworkCanGoAndComeBack(): Unit = runBlocking {
        assumeTrue("Only root can turn off the Wi-Fi of Android 8", isNew)
        downloads.add(media, DownloadOptions(needsUnmetered = false))
        awaitStatus(Running)
        leaveTheApp()
        try {
            turnNetworks("disable")
            awaitStatus(Waiting)
        } finally {
            turnNetworks("enable")
        }
        awaitStatus(Running)
        val _ = gate.complete(Unit)
        awaitStatus(Done)
    }

    private fun turnNetworks(how: String) {
        for (network in listOf("wifi", "data")) {
            instrumentation.uiAutomation.executeShellCommand("svc $network $how").use { output ->
                val _ = FileInputStream(output.fileDescriptor).readBytes() // it is over when this is
            }
        }
    }

    @Test
    fun theButtonPausesAndTheAppGoesOn(): Unit = runBlocking {
        downloads.add(media, DownloadOptions(needsUnmetered = false))
        awaitStatus(Running)
        await("the button") { notification()?.actions?.size == 1 }
        assertNotNull(notification()).actions.single().actionIntent.send()
        awaitStatus(Paused)
        await("the end of the notification") { notification() == null && jobs() == 0 }
        downloads.resume(media.id)
        awaitStatus(Running)
        val _ = gate.complete(Unit)
        awaitStatus(Done)
    }

    @Test
    fun aDownloadThatComesAtTheEndOfAnotherOneIsNotForgotten(): Unit = runBlocking {
        val _ = gate.complete(Unit)
        repeat(10) {
            downloads.add(media, DownloadOptions(needsUnmetered = false))
            awaitStatus(Done)
            downloads.remove(media.id)
        }
    }
}
