package com.xvpfoundation.xvp.downloads

import android.app.Activity
import android.app.Application
import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import androidx.annotation.RequiresApi

/** Has Android go on with the downloads when nobody sees the app. */
internal class AndroidCarrier(private val context: Context, private val downloads: Downloads) : Carrier {
    private val main = Handler(Looper.getMainLooper())
    private var hasWarned = false
    private var waitsForActivity = false

    /** The app can be about to make its [Downloads], so ask it a moment later. */
    override fun carry(unmetered: Set<Boolean>) {
        main.post {
            if (context.host?.downloads === downloads) start(unmetered) else warn()
        }
    }

    private fun warn() {
        if (hasWarned) return
        hasWarned = true
        logWarning("The Application is no DownloadsHost with these Downloads, so only Downloads.run() goes on with them")
    }

    private fun start(unmetered: Set<Boolean>) {
        val isStarted =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                unmetered.map(::schedule).all { it } // one that Android refuses does not keep back the other
            } else {
                startService()
            }
        if (!isStarted) awaitActivity()
    }

    /** False if nobody sees the app. */
    private fun startService(): Boolean =
        try {
            context.startForegroundService(Intent(context, TransferService::class.java)) != null
        } catch (_: IllegalStateException) {
            false
        }

    /** False if nobody sees the app. */
    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private fun schedule(isUnmetered: Boolean): Boolean {
        val scheduler = context.getSystemService(JobScheduler::class.java)
        val id = if (isUnmetered) TransferJob.UNMETERED else TransferJob.ANY
        if (scheduler.getPendingJobReason(id) == JobScheduler.PENDING_JOB_REASON_USER) {
            // The viewer has stopped the app in the list of what runs, and that was meant for the downloads, too.
            scheduler.cancel(id)
            downloads.pauseAll()
            return true
        }
        // Another one with its ID would end it.
        if (scheduler.getPendingJob(id) != null) return true
        val network = if (isUnmetered) JobInfo.NETWORK_TYPE_UNMETERED else JobInfo.NETWORK_TYPE_ANY
        val job =
            JobInfo.Builder(id, ComponentName(context, TransferJob::class.java))
                .setUserInitiated(true)
                .setRequiredNetworkType(network)
                .setPersisted(true)
                .build()
        return scheduler.schedule(job) == JobScheduler.RESULT_SUCCESS
    }

    /** Android lets nobody start such a thing from the background, so the next time that somebody opens the app. */
    private fun awaitActivity() {
        if (waitsForActivity) return
        waitsForActivity = true
        val application = context as Application
        application.registerActivityLifecycleCallbacks(
            object : Application.ActivityLifecycleCallbacks {
                override fun onActivityStarted(activity: Activity) {
                    application.unregisterActivityLifecycleCallbacks(this)
                    waitsForActivity = false
                    downloads.carryOn() // with all that waits by then
                }

                override fun onActivityCreated(activity: Activity, state: Bundle?) = Unit

                override fun onActivityResumed(activity: Activity) = Unit

                override fun onActivityPaused(activity: Activity) = Unit

                override fun onActivityStopped(activity: Activity) = Unit

                override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit

                override fun onActivityDestroyed(activity: Activity) = Unit
            }
        )
    }
}

internal val Context.host: DownloadsHost?
    get() = applicationContext as? DownloadsHost
