package com.xvpfoundation.xvp.downloads

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.text.format.Formatter

/** Says which download goes on, and how far it is. */
internal class DownloadNotification(private val context: Context) {
    init {
        val name = context.getString(R.string.xvp_download_channel)
        val channel = NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) }
        context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    }

    fun of(items: List<Download>): Notification {
        val running = items.find { it.status == DownloadStatus.Running }
        val item = running ?: items.find { it.status == DownloadStatus.Waiting }
        val builder =
            Notification.Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.xvp_download)
                .setContentTitle(item?.media?.title ?: context.applicationInfo.loadLabel(context.packageManager))
                .setContentIntent(openApp())
                .setCategory(Notification.CATEGORY_PROGRESS)
                .setOnlyAlertOnce(true)
                .setOngoing(true)
                .setShowWhen(false)
        if (item != null) builder.addAction(pause(item.media.id))
        if (running == null) return builder.setContentText(context.getString(R.string.xvp_download_waiting)).build()
        val fraction = running.fraction
        val total = running.totalBytes
        if (total != null) {
            val sizes = listOf(running.receivedBytes, total).map { Formatter.formatShortFileSize(context, it) }
            builder.setContentText(context.getString(R.string.xvp_download_size, sizes[0], sizes[1]))
        }
        return builder.setProgress(STEPS, ((fraction ?: 0f) * STEPS).toInt(), fraction == null).build()
    }

    private fun openApp(): PendingIntent? =
        context.packageManager.getLaunchIntentForPackage(context.packageName)?.let {
            PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE)
        }

    private fun pause(id: String): Notification.Action {
        val intent = Intent(context, PauseReceiver::class.java).putExtra(PauseReceiver.ID, id)
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        return Notification.Action.Builder(
                Icon.createWithResource(context, R.drawable.xvp_download_pause),
                context.getString(R.string.xvp_download_pause),
                PendingIntent.getBroadcast(context, 0, intent, flags),
            )
            .build()
    }

    companion object {
        // An app has notifications of its own, and the numbers must not be the same.
        const val ID = 0x585652
        private const val CHANNEL = "xvp_downloads"
        private const val STEPS = 1000
    }
}

/** The button of the notification. */
internal class PauseReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getStringExtra(ID) ?: return
        context.host?.downloads?.pause(id)
    }

    companion object {
        const val ID = "id"
    }
}
