package com.xvpfoundation.xvp.downloads

import android.app.job.JobParameters
import android.app.job.JobService
import android.os.Build
import androidx.annotation.RequiresApi
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Downloads from Android 14 on. Android starts it when there is a network, and again after a restart of the device. */
@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
internal class TransferJob : JobService() {
    private val scope = CoroutineScope(SupervisorJob() + MainThread)
    private val work = HashMap<Int, Job>()

    override fun onStartJob(params: JobParameters): Boolean {
        val downloads = host?.downloads ?: return false
        val notification = DownloadNotification(this)
        fun show() =
            setNotification(
                params,
                DownloadNotification.ID, // both jobs share it
                notification.of(downloads.items.value),
                JOB_END_NOTIFICATION_POLICY_REMOVE,
            )
        show() // Android gives us only some seconds for the first one
        work[params.jobId] = scope.launch {
            val showing = launch {
                downloads.items.collect {
                    show()
                    delay(1.seconds) // Android drops what comes more often
                }
            }
            downloads.run(isPatient = false)
            showing.cancel()
            work.remove(params.jobId)
            // Something is left if the network has just gone.
            jobFinished(params, downloads.isWaitingFor(unmetered = params.jobId == UNMETERED))
        }
        return true
    }

    /** The network has gone, for example. Android starts the job again when there is another one. */
    override fun onStopJob(params: JobParameters): Boolean {
        work.remove(params.jobId)?.cancel()
        if (params.stopReason != JobParameters.STOP_REASON_USER) return true
        host?.downloads?.pauseAll()
        return false
    }

    override fun onDestroy() {
        scope.cancel()
        // Something can have come in the last moment, when the job was over but still there.
        host?.downloads?.carryOn()
        super.onDestroy()
    }

    companion object {
        // An app has jobs of its own, and the numbers must not be the same.
        const val ANY = 0x585650
        const val UNMETERED = 0x585651
    }
}
