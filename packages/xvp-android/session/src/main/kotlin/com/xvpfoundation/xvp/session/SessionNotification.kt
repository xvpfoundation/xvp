package com.xvpfoundation.xvp.session

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.media.session.MediaSession
import android.media.session.PlaybackState
import androidx.annotation.DrawableRes

/** Draws the notification. From Android 13 on, the system takes only the session from it and draws the rest alone. */
internal class SessionNotification(
    private val context: Context,
    private val token: MediaSession.Token,
    private val openApp: PendingIntent?,
    @param:DrawableRes private val icon: Int,
) {
    fun of(controls: Controls, about: About): Notification {
        val row = controls.row()
        val compact = IntArray(minOf(row.size, 3)) { it }
        val dismiss = context.command(Foreground.DISMISS)
        return builder(context, icon)
            .setContentTitle(about.title ?: context.applicationInfo.loadLabel(context.packageManager))
            .setContentText(about.artist)
            .setLargeIcon(about.artwork)
            .setContentIntent(openApp)
            .setDeleteIntent(dismiss)
            .setOnlyAlertOnce(true)
            .setStyle(Notification.MediaStyle().setMediaSession(token).setShowActionsInCompactView(*compact))
            .apply { row.forEach { addAction(it.action()) } }
            .build()
    }

    /** At the places where Android 13 puts them: "previous", "play" and "next", and buttons of the app fill the gaps. */
    private fun Controls.row(): List<SessionButton.Face> {
        fun has(action: Long) = actions and action != 0L
        val others = buttons.toMutableList()
        val before = if (has(PlaybackState.ACTION_SKIP_TO_PREVIOUS)) previous else others.removeFirstOrNull()
        val after = if (has(PlaybackState.ACTION_SKIP_TO_NEXT)) next else others.removeFirstOrNull()
        val isOn = state == PlaybackState.STATE_PLAYING || state == PlaybackState.STATE_BUFFERING
        return listOfNotNull(before, if (isOn) pause else play, after) + others
    }

    private val play = face(PLAY, R.string.xvp_session_play, R.drawable.xvp_session_play)
    private val pause = face(PAUSE, R.string.xvp_session_pause, R.drawable.xvp_session_pause)
    private val previous = face(PREVIOUS, R.string.xvp_session_previous, R.drawable.xvp_session_previous)
    private val next = face(NEXT, R.string.xvp_session_next, R.drawable.xvp_session_next)

    private fun face(id: String, label: Int, icon: Int) = SessionButton.Face(id, context.getString(label), icon)

    private fun SessionButton.Face.action(): Notification.Action =
        Notification.Action.Builder(Icon.createWithResource(context, icon), label, context.command(id)).build()

    companion object {
        const val PLAY = "${PREFIX}PLAY"
        const val PAUSE = "${PREFIX}PAUSE"
        const val PREVIOUS = "${PREFIX}PREVIOUS"
        const val NEXT = "${PREFIX}NEXT"
    }
}

/** For the moment in which there is nothing to show any more. */
internal fun emptyNotification(context: Context): Notification =
    builder(context, R.drawable.xvp_session_play).build()

private fun builder(context: Context, icon: Int): Notification.Builder {
    val name = context.getString(R.string.xvp_session_channel)
    val channel = NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) }
    context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    return Notification.Builder(context, CHANNEL)
        .setSmallIcon(icon)
        .setShowWhen(false)
        .setVisibility(Notification.VISIBILITY_PUBLIC)
}

private fun Context.command(id: String): PendingIntent {
    val intent = Intent(this, PlaybackService::class.java).setAction(id)
    return PendingIntent.getService(this, 0, intent, PendingIntent.FLAG_IMMUTABLE)
}

private const val CHANNEL = "xvp_playback"
