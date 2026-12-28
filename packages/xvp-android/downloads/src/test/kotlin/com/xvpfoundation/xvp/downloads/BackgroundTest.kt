@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.downloads

import android.app.Activity
import android.app.Application
import android.app.Notification
import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.content.Context
import android.net.NetworkCapabilities
import android.os.Build
import android.os.Looper
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.Media
import java.io.File
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlin.time.toJavaDuration
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowJobScheduler
import org.robolectric.shadows.ShadowPowerManager

/** An app with downloads, as `README.md` shows it. */
internal class FilmApp : Application(), DownloadsHost {
    val server = Server()
    val directory: File = Files.createTempDirectory("films").toFile()

    override val downloads by lazy {
        Downloads(
            directory,
            server,
            FakePlanner(),
            MutableStateFlow(Connection(isOnline = true)),
            Dispatchers.Unconfined,
            TimeSource.Monotonic,
            free = { Long.MAX_VALUE },
            carrier = { AndroidCarrier(this, it) },
        )
    }

    override fun onTerminate() {
        directory.deleteRecursively()
        super.onTerminate()
    }
}

/** Takes no job of the viewer while nobody sees the app, as Android does. */
@Implements(className = "android.app.JobSchedulerImpl", isInAndroidSdk = false)
internal class StrictScheduler : ShadowJobScheduler.ShadowJobSchedulerImpl() {
    @Implementation
    override fun schedule(job: JobInfo): Int = if (isSeen) super.schedule(job) else JobScheduler.RESULT_FAILURE

    companion object {
        var isSeen = true
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(application = FilmApp::class)
class BackgroundTest {

    private val app by lazy { RuntimeEnvironment.getApplication() as FilmApp }
    private val media = Media("https://example.com/film.mp4", id = "film", title = "Night Signal")

    private fun settle() = shadowOf(Looper.getMainLooper()).idle()

    private fun awaitStatus(status: DownloadStatus) = runBlocking {
        val _ = withTimeout(10.seconds) { app.downloads.items.first { items -> items.all { it.status == status } } }
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE, Build.VERSION_CODES.VANILLA_ICE_CREAM])
    fun aNewAndroidGetsAJobOfTheViewer() {
        app.downloads.add(media)
        settle()
        val job = assertNotNull(app.getSystemService(JobScheduler::class.java).allPendingJobs.single())
        assertTrue(job.isUserInitiated)
        assertTrue(job.isPersisted)
        val network = assertNotNull(job.requiredNetwork)
        assertTrue(network.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED))
        assertTrue(network.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED), "as in Context.network")
        assertNull(shadowOf(app).nextStartedService)

        // One that may cost something gets another job.
        app.downloads.add(media.copy(id = "other"), DownloadOptions(needsUnmetered = false))
        settle()
        val jobs = app.getSystemService(JobScheduler::class.java).allPendingJobs
        assertEquals(setOf(TransferJob.UNMETERED, TransferJob.ANY), jobs.map(JobInfo::getId).toSet())
        assertEquals(1, jobs.count { it.requiredNetwork!!.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) })
    }

    /** Such as after a message from a server. Everything that came in the meantime starts when somebody opens the app. */
    @Test
    @Config(sdk = [Build.VERSION_CODES.VANILLA_ICE_CREAM], shadows = [StrictScheduler::class])
    fun whatComesInTheBackgroundStartsWithTheApp() {
        StrictScheduler.isSeen = false
        app.downloads.add(media)
        settle()
        app.downloads.add(media.copy(id = "other"), DownloadOptions(needsUnmetered = false))
        settle()
        val scheduler = app.getSystemService(JobScheduler::class.java)
        assertTrue(scheduler.allPendingJobs.isEmpty())
        StrictScheduler.isSeen = true
        val activity = Robolectric.buildActivity(Activity::class.java).create().start()
        settle()
        assertEquals(setOf(TransferJob.UNMETERED, TransferJob.ANY), scheduler.allPendingJobs.map(JobInfo::getId).toSet())
        activity.stop().destroy()
    }

    /** Nothing in the list changes for minutes then, and a processor that sleeps would never try again. */
    @Test
    @Config(sdk = [Build.VERSION_CODES.TIRAMISU])
    fun theDeviceStaysAwakeWhileAServerIsGone() {
        app.server.onWrite = { awaitCancellation() }
        app.server.files[media.uri] = film()
        app.downloads.add(media)
        val service = Robolectric.buildService(TransferService::class.java).create().startCommand(0, 1)
        settle()
        assertEquals(DownloadStatus.Running, app.downloads.items.value.single().status)
        val lock = ShadowPowerManager.getLatestWakeLock()
        shadowOf(Looper.getMainLooper()).idleFor(5.minutes.toJavaDuration())
        assertTrue(lock.isHeld)
        service.destroy()
        assertFalse(lock.isHeld)
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.O, Build.VERSION_CODES.R, Build.VERSION_CODES.TIRAMISU])
    fun anOldAndroidGetsAService() {
        app.server.files[media.uri] = film()
        app.downloads.add(media)
        settle()
        val intent = assertNotNull(shadowOf(app).nextStartedService)
        assertEquals(TransferService::class.java.name, intent.component?.className)
        val service = Robolectric.buildService(TransferService::class.java, intent).create().startCommand(0, 1)
        assertNotNull(shadowOf(service.get()).lastForegroundNotification)
        awaitStatus(DownloadStatus.Done)
        settle()
        assertTrue(shadowOf(service.get()).isStoppedBySelf)
        service.destroy()
        assertTrue(app.getSystemService(JobScheduler::class.java).allPendingJobs.isEmpty())
    }

    /** Android 8 does that after the end of the process. */
    @Test
    @Config(sdk = [Build.VERSION_CODES.O])
    fun aServiceGoesOnThatIsOnlyCreated() {
        app.server.files[media.uri] = film()
        app.downloads.add(media)
        val service = Robolectric.buildService(TransferService::class.java).create()
        assertNotNull(shadowOf(service.get()).lastForegroundNotification)
        awaitStatus(DownloadStatus.Done)
        settle()
        assertTrue(shadowOf(service.get()).isStoppedBySelf)
        service.destroy()
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.TIRAMISU])
    fun aServiceThatAndroidStartsWithNothingToDoEnds() {
        val service = Robolectric.buildService(TransferService::class.java).create()
        service.get().onStartCommand(null, 0, 1)
        settle()
        assertTrue(shadowOf(service.get()).isStoppedBySelf)
        service.destroy()
    }

    @Test
    @Config(application = Application::class)
    fun withoutAHostNothingStarts() {
        val app = RuntimeEnvironment.getApplication()
        val downloads = plain(app, Dispatchers.Unconfined)
        downloads.add(media)
        settle()
        assertNull(shadowOf(app).nextStartedService)
        assertTrue(app.getSystemService(JobScheduler::class.java).allPendingJobs.isEmpty())
    }

    private fun plain(context: Context, dispatcher: CoroutineDispatcher) =
        Downloads(
            Files.createTempDirectory("films").toFile().apply(File::deleteOnExit),
            { _, _ -> awaitCancellation() },
            FakePlanner(),
            MutableStateFlow(Connection(isOnline = true)),
            dispatcher,
            TimeSource.Monotonic,
            free = { Long.MAX_VALUE },
            carrier = { AndroidCarrier(context, it) },
        )

    @Test
    @Config(sdk = [Build.VERSION_CODES.O, Build.VERSION_CODES.VANILLA_ICE_CREAM])
    fun theNotificationSaysWhatGoesOn() {
        val notification = DownloadNotification(app)
        val waiting = notification.of(listOf(Download(media, DownloadStatus.Waiting)))
        assertEquals("Night Signal", waiting.extras.getCharSequence(Notification.EXTRA_TITLE).toString())
        assertEquals("Waiting for a network", waiting.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals(0, waiting.extras.getInt(Notification.EXTRA_PROGRESS_MAX))

        val other = Download(media.copy(id = "other", title = "Other"), DownloadStatus.Waiting)
        val running = Download(media, DownloadStatus.Running, receivedBytes = 1_000_000, totalBytes = 4_000_000)
        val shown = notification.of(listOf(other, running))
        assertEquals("Night Signal", shown.extras.getCharSequence(Notification.EXTRA_TITLE).toString())
        val max = shown.extras.getInt(Notification.EXTRA_PROGRESS_MAX)
        assertEquals(0.25f, shown.extras.getInt(Notification.EXTRA_PROGRESS).toFloat() / max)
        assertFalse(shown.extras.getBoolean(Notification.EXTRA_PROGRESS_INDETERMINATE))

        // Nobody knows the size yet.
        val new = notification.of(listOf(Download(media, DownloadStatus.Running)))
        assertTrue(new.extras.getBoolean(Notification.EXTRA_PROGRESS_INDETERMINATE))
        // Without anything to do there is no button.
        assertEquals(0, notification.of(emptyList()).actions.orEmpty().size)
    }

    @Test
    fun theButtonOfTheNotificationPauses() {
        app.downloads.add(media)
        val shown = DownloadNotification(app).of(app.downloads.items.value)
        shown.actions.single().actionIntent.send()
        settle()
        assertEquals(DownloadStatus.Paused, app.downloads.items.value.single().status)
    }

    @Test
    fun theTextsAreThereInEveryLanguage() {
        val texts =
            listOf("en", "ar").map { language ->
                RuntimeEnvironment.setQualifiers(language)
                app.getString(R.string.xvp_download_waiting)
            }
        assertEquals(texts.size, texts.toSet().size)
        for (language in listOf("fr", "es", "de")) {
            RuntimeEnvironment.setQualifiers(language)
            assertEquals(texts.first(), app.getString(R.string.xvp_download_waiting))
        }
    }
}
