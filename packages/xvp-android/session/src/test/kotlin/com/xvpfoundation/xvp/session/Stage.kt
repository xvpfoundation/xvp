package com.xvpfoundation.xvp.session

import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import android.media.MediaMetadata
import android.media.session.PlaybackState
import android.os.Looper
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlin.time.toJavaDuration
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ServiceController
import org.robolectric.shadow.api.Shadow

/** A session on a simulated player, and an Android that starts and ends its service. */
@OptIn(ExperimentalCoroutinesApi::class)
internal class Stage(
    private val scope: TestScope,
    buttons: List<SessionButton> = emptyList(),
    playsInBackground: Boolean = true,
    catalog: (Media) -> SimulatedMedia = { SimulatedMedia() },
) {
    val app: Application = RuntimeEnvironment.getApplication()
    val simulation = PlayerSimulation(scope, catalog = catalog)
    val player = simulation.player
    val session = PlaybackSession(app, player, playsInBackground, buttons = buttons)
    private var service: ServiceController<PlaybackService>? = null

    val isForeground: Boolean
        get() = service?.get()?.let { !shadowOf(it).isForegroundStopped && shadowOf(it).lastForegroundNotification != null } == true

    val notification: Notification?
        get() = shadowOf(app.getSystemService(NotificationManager::class.java)).allNotifications.firstOrNull()

    /** What the buttons of the notification say. */
    val row: List<String>
        get() = notification?.actions.orEmpty().map { it.title.toString() }

    val seen: SeenSession = Shadow.extract(session.platform)
    val state: PlaybackState
        get() = seen.states.last()

    val metadata: MediaMetadata
        get() = seen.metadata.last()

    /** Whether [action] is offered. */
    fun offers(action: Long) = state.actions and action != 0L

    /** What the lock screen, a headset or a car asks for. */
    fun ask(command: Commands.() -> Unit) {
        session.commands.command()
        settle()
    }

    init {
        settle()
    }

    /** What has happened up to now reaches Android, and its answer the app. */
    fun settle() {
        repeat(3) {
            scope.testScheduler.runCurrent()
            shadowOf(Looper.getMainLooper()).idle()
            while (true) start(shadowOf(app).nextStartedService ?: break)
            val service = service ?: return@repeat
            if (shadowOf(service.get()).isStoppedBySelf) {
                service.destroy()
                this.service = null
            }
        }
    }

    fun start(intent: Intent) {
        val service = service ?: Robolectric.buildService(PlaybackService::class.java).create().also { service = it }
        service.get().onStartCommand(intent, 0, 1)
    }

    /** A tap on a button of the notification. */
    fun tap(label: String) {
        val action = checkNotNull(notification).actions.first { it.title == label }
        action.actionIntent.send()
        settle()
    }

    fun swipe() {
        checkNotNull(notification).deleteIntent.send()
        settle()
    }

    fun removeTask() {
        service?.get()?.onTaskRemoved(null)
        settle()
    }

    /** @param step the two clocks of a test differ by so much in between */
    fun pass(time: Duration, step: Duration = 1.seconds) {
        var left = time
        while (left.isPositive()) {
            val next = minOf(left, step)
            scope.testScheduler.advanceTimeBy(next)
            shadowOf(Looper.getMainLooper()).idleFor(next.toJavaDuration())
            settle()
            left -= next
        }
    }

    fun play(vararg ids: String) {
        player.play(ids.map(::item))
        pass(1.seconds)
    }
}

internal fun item(id: String) = Media("https://example.com/$id.mp3?token=secret", id = id, title = "Title of $id")

/** Runs [test] and ends the session, because the service of the next test is the same one. */
internal fun stage(
    buttons: List<SessionButton> = emptyList(),
    playsInBackground: Boolean = true,
    catalog: (Media) -> SimulatedMedia = { SimulatedMedia() },
    test: suspend Stage.() -> Unit,
) = runTest {
    val stage = Stage(this, buttons, playsInBackground, catalog)
    try {
        stage.test()
    } finally {
        stage.session.close()
        stage.settle()
    }
}
