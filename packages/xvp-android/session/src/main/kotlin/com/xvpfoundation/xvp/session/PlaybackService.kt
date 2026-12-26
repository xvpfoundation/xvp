package com.xvpfoundation.xvp.session

import android.Manifest
import android.annotation.SuppressLint
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import androidx.annotation.RequiresPermission
import java.lang.ref.WeakReference
import kotlin.time.Duration.Companion.minutes

/** Tells Android that the app plays. It is only there for that: all that it does is in [Foreground]. */
internal class PlaybackService : Service() {
    private var lastStart = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStart = startId
        Foreground.arrive(this, intent?.action)
        return START_NOT_STICKY
    }

    /** The viewer has swiped the app away. What plays goes on, and what does not has no reason to stay. */
    override fun onTaskRemoved(rootIntent: Intent?): Unit = Foreground.dismiss()

    override fun onDestroy(): Unit = Foreground.gone(this)

    /** Leaves, unless somebody has started it again in the meantime. */
    fun end(notification: Int) {
        stopForeground(notification)
        stopSelf(lastStart)
    }
}

/**
 * The service of the app, and the session that it is there for: the one that has played last. All of it is on the main
 * thread.
 */
@SuppressLint("MissingPermission", "StaticFieldLeak") // see notifyAgain. Each session is let go of when it ends
internal object Foreground {
    private val handler = Handler(Looper.getMainLooper())
    private val detach = Runnable { detach() }
    private var session: PlaybackSession?
        get() = known.get()
        set(value) {
            known = WeakReference(value)
            held = value
        }

    private var known = WeakReference<PlaybackSession>(null)

    /** The same one as long as it needs the service. After that a player that nobody has closed can end by itself. */
    private var held: PlaybackSession? = null

    /** Only while it is in the foreground. */
    private var service: PlaybackService? = null
    private var isComing = false

    /** What needs the service first. Only the last wish counts. */
    private var waiting: (() -> Unit)? = null

    /** @param isNew whether the notification has to change */
    fun sound(session: PlaybackSession, isNew: Boolean) {
        val isOther = this.session !== session
        this.session = session
        handler.removeCallbacks(detach)
        if (service == null) come(session.context) else if (isNew || isOther) session.notifyAgain()
    }

    fun rest(session: PlaybackSession, isNew: Boolean) {
        if (this.session !== session || !isNew) return
        session.notifyAgain()
        stayForNow()
    }

    fun leave(session: PlaybackSession) {
        if (this.session !== session) return
        this.session = null
        waiting = null
        handler.removeCallbacks(detach)
        service?.end(Service.STOP_FOREGROUND_REMOVE)
        service = null
        session.context.notifications.cancel(NOTIFICATION)
    }

    /** A session has gone that nobody has closed. Its notification stays only if it belongs to another one by now. */
    fun forget(context: Context) {
        if (session == null) context.notifications.cancel(NOTIFICATION)
    }

    fun begin(session: PlaybackSession, act: () -> Unit) {
        this.session = session
        if (service != null) return act()
        waiting = act
        come(session.context)
    }

    fun dismiss() {
        session?.dismiss()
    }

    private fun come(context: Context) {
        if (isComing) return
        val intent = Intent(context, PlaybackService::class.java)
        isComing =
            try {
                // This one promises nothing, so it does no harm if the sound is over before the service is there.
                context.startService(intent) != null
            } catch (_: IllegalStateException) {
                try {
                    context.startForegroundService(intent) != null // nobody sees the app
                } catch (error: IllegalStateException) {
                    refuse(error)
                    false
                }
            }
    }

    fun arrive(service: PlaybackService, action: String?) {
        if (action == DISMISS) {
            dismiss()
            if (this.service == null) service.end(Service.STOP_FOREGROUND_REMOVE)
            return
        }
        isComing = false
        val session = session
        try {
            // Always, because Android ends an app that has promised this and does not do it.
            service.startForeground(NOTIFICATION, session?.notification() ?: emptyNotification(service))
        } catch (error: IllegalStateException) {
            refuse(error)
            return service.end(Service.STOP_FOREGROUND_DETACH)
        }
        // A button of a notification that is older than this process, or a sound that is over already.
        if (session == null) return service.end(Service.STOP_FOREGROUND_REMOVE)
        this.session = session
        this.service = service
        stayForNow()
        val act = waiting
        waiting = null
        act?.invoke()
        if (action != null) session.press(action)
        session.update()
    }

    fun gone(service: PlaybackService) {
        if (this.service !== service) return
        this.service = null
        held = null
    }

    /** In the background it would play without a sound. */
    private fun refuse(error: IllegalStateException) {
        logWarning("Android does not let the app play in the background now", error)
        waiting = null
        session?.player?.pause()
        if (service == null) held = null
    }

    /** After a pause the viewer can go on for a while as if there had been none, also from a headset. */
    private fun stayForNow() {
        handler.removeCallbacks(detach)
        if (service != null) handler.postDelayed(detach, patience.inWholeMilliseconds)
    }

    /** Only the notification stays. */
    private fun detach() {
        service?.end(Service.STOP_FOREGROUND_DETACH)
        service = null
        held = null
    }

    /**
     * Android asks for no permission for the notification of a media session. Lint does not know that, and only this
     * annotation keeps it from telling each app to ask its viewers.
     */
    @RequiresPermission(Manifest.permission.POST_NOTIFICATIONS)
    private fun PlaybackSession.notifyAgain() = context.notifications.notify(NOTIFICATION, notification())

    private val Context.notifications: NotificationManager
        get() = getSystemService(NotificationManager::class.java)

    private val patience = 10.minutes
    private const val NOTIFICATION = 0x585650
    const val DISMISS = "${PREFIX}DISMISS"
}
