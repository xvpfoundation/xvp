package com.xvpfoundation.xvp.downloads

import android.annotation.SuppressLint
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Downloads before Android 14. It also waits for a network, because nobody could start it again from the background. */
internal class TransferService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + MainThread)
    private var work: Job? = null
    private var lastStart = -1 // none, and then nothing keeps it from its end
    private val notification by lazy { DownloadNotification(this) }
    private val wakeLock by lazy {
        val manager = getSystemService(PowerManager::class.java)
        manager.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "xvp:downloads").apply { setReferenceCounted(false) }
    }

    /** After the end of the process, Android 8 creates it again and says no more. So this is a start as well. */
    override fun onCreate() {
        super.onCreate()
        val _ = begin()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStart = startId
        return if (begin()) START_STICKY else START_NOT_STICKY
    }

    private fun begin(): Boolean {
        val downloads = host?.downloads
        if (!show(downloads?.items?.value.orEmpty()) || downloads == null) {
            stopSelf()
            return false
        }
        if (work == null) work = scope.launch { work(downloads) }
        return true
    }

    /** Android wants this after each start. False if it does not allow that, as after the end of the process. */
    private fun show(items: List<Download>): Boolean {
        val notification = notification.of(items)
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(DownloadNotification.ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
            } else {
                startForeground(DownloadNotification.ID, notification)
            }
        } catch (error: IllegalStateException) {
            logWarning("Android does not let the downloads go on before somebody opens the app", error)
            return false
        }
        return true
    }

    @SuppressLint("WakelockTimeout") // the end of the download, of the service or of the process ends it
    private suspend fun work(downloads: Downloads) {
        val showing = scope.launch {
            val manager = getSystemService(NotificationManager::class.java)
            downloads.items.collect { items ->
                manager.notify(DownloadNotification.ID, notification.of(items))
                // A device that waits for a network can sleep. One that waits for a server cannot, or it would never ask
                // again. There is no limit, because nothing in the list changes then for minutes.
                if (items.any { it.status == DownloadStatus.Running }) {
                    wakeLock.acquire()
                } else {
                    wakeLock.release()
                }
                delay(1.seconds) // Android drops what comes more often
            }
        }
        do {
            // Something can come between the end and the stop, and that starts the service once more.
            val start = lastStart
            downloads.run()
        } while (!stopSelfResult(start))
        showing.cancel()
    }

    override fun onDestroy() {
        scope.cancel()
        wakeLock.release()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null
}
