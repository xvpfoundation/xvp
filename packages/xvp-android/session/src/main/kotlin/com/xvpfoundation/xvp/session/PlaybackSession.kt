@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.session

import android.annotation.SuppressLint
import android.app.Notification
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.media.session.MediaController
import android.media.session.MediaSession
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.annotation.DrawableRes
import com.xvpfoundation.xvp.DelicateXvpApi
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.PauseReason
import com.xvpfoundation.xvp.PlaybackQueue
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerMoment
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.XvpPlayer
import java.lang.ref.WeakReference
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * Shows [player] to Android. From then on it plays in the background, with a notification, and the lock screen, headsets,
 * watches, cars and voice commands on a TV control it:
 * ```kotlin
 * val player = XvpPlayer(context)
 * val session = PlaybackSession(context, player)
 * ```
 *
 * The session brings its own service, notification and permissions, and viewers have to permit nothing. The service is
 * there while something plays, and for ten minutes of a pause. A video on a TV stops with the app, as Google wants it.
 * For an app on Google Play, declare in the Play Console that it has a foreground service for media playback.
 *
 * It lives until you [close] it or the player. Both belong into something that outlives a screen, such as a `ViewModel`,
 * or the `Application` if sound shall go on after somebody has closed the app. A second session for the same player
 * closes the first one.
 *
 * Take either this or a `MediaSession` of Media3 around `asMedia3Player`. With both, Android shows two players.
 *
 * You can call everything from any thread.
 *
 * @param openApp what a tap on the notification opens. Null for the screen that the launcher opens
 * @param icon what stands for the app in the status bar, white on nothing
 */
public class PlaybackSession(
    context: Context,
    internal val player: XvpPlayer,
    playsInBackground: Boolean = true,
    openApp: PendingIntent? = null,
    @DrawableRes icon: Int = R.drawable.xvp_session_play,
    buttons: List<SessionButton> = emptyList(),
) : AutoCloseable {
    internal val context: Context = context.applicationContext

    /** Another number after each change of what the app can set here. */
    private val changes = MutableStateFlow(0)
    private val handler = Handler(Looper.getMainLooper())
    private val scope = CoroutineScope(SupervisorJob() + LooperDispatcher(Looper.getMainLooper(), WeakReference(this)))
    internal val platform = MediaSession(this.context, "XVP")
    internal val commands = Commands(this)
    private val opening = openApp ?: this.context.launcher()
    private val notifications = SessionNotification(this.context, platform.sessionToken, opening, icon)

    // What Android knows. All of it is on the main thread.
    private var controls: Controls? = null
    private var about: About? = null
    private var items: List<Media> = emptyList()

    /** Looks for something to play in the library. */
    private var search: Job? = null

    /** Whether the viewer has put the notification away. It comes back with the sound. */
    private var isDismissed = false

    /** Nobody says that a part that repeats has begun again, and controllers count on past its end. */
    private val round = Runnable {
        controls?.let { platform.setPlaybackState(it.at(player.progress())) }
        awaitRound(player.state.value)
    }

    internal val token: MediaSession.Token = platform.sessionToken
    internal val controller: MediaController
        get() = platform.controller

    /**
     * Whether playback goes on when nobody can see the app. If not, there is no notification, and what plays waits until
     * the viewer is back. This sets [XvpPlayer.setPlaysInBackground], so leave that alone.
     */
    @OptIn(DelicateXvpApi::class)
    @Volatile
    public var playsInBackground: Boolean = playsInBackground
        set(value) {
            field = value
            player.setPlaysInBackground(value)
            changes.update { it + 1 }
        }

    /**
     * Your buttons, in their order. While there are none, a single item has ten seconds back and forward, and a queue has
     * "previous" and "next", which it always has.
     */
    @Volatile
    public var buttons: List<SessionButton> = buttons.toList()
        set(value) {
            field = value.toList()
            changes.update { it + 1 }
        }

    init {
        for (other in player.companions) if (other is PlaybackSession) other.close()
        player.companions += this
        this.playsInBackground = playsInBackground
        platform.setSessionActivity(opening)
        platform.setCallback(commands, handler)
        if (this.context.hasLibrary) hearButtonsWhenGone()
        else if (this.context is PlaybackLibraryHost) logWarning("The library is off. Set the bool xvp_library to true")
        scope.follow(combine(player.change, changes) { _, _ -> }, WeakReference(this), this.context, platform)
    }

    /** Ends the session and its notification. The player stays, and no longer plays in the background. */
    override fun close() {
        if (!player.companions.remove(this)) return
        scope.cancel()
        @OptIn(DelicateXvpApi::class) player.setPlaysInBackground(false)
        onMain {
            handler.removeCallbacks(round)
            Foreground.leave(this)
            platform.release()
        }
    }

    private fun onMain(act: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) act() else handler.post(act)
    }

    /** A headset can start the app again. */
    private fun hearButtonsWhenGone() {
        val receiver = ComponentName(context, MediaButtonReceiver::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            try {
                platform.setMediaButtonBroadcastReceiver(receiver)
            } catch (error: IllegalArgumentException) {
                logWarning("This device takes no receiver for media buttons", error) // some of Motorola
            }
        } else {
            val intent = Intent(Intent.ACTION_MEDIA_BUTTON).setComponent(receiver)
            @SuppressLint("UnspecifiedImmutableFlag") // Android puts the key into it, and before 12 it always can
            val pending = PendingIntent.getBroadcast(context, 0, intent, 0)
            @Suppress("DEPRECATION") platform.setMediaButtonReceiver(pending)
        }
    }

    // What Android sees

    internal fun update() {
        val moment = player.moment()
        if (moment.isClosed) return close()
        val status = moment.state.status
        val controls = moment.controls(context, buttons)
        val about = moment.about()
        if (moment.state.queue.items != items) {
            items = moment.state.queue.items
            platform.setQueue(moment.state.lines())
        }
        val isNew = controls != this.controls || about != this.about
        if (about != this.about) platform.setMetadata(about.toMetadata())
        if (controls != this.controls) platform.setPlaybackState(controls.at(moment.progress))
        this.controls = controls
        this.about = about
        awaitRound(moment.state)
        // What waits only because nobody sees it leaves the buttons of a headset to other apps.
        platform.isActive = status != PlaybackStatus.Idle && !status.isHidden

        when (moment.presence()) {
            Presence.Sounds -> {
                isDismissed = false
                Foreground.sound(this, isNew)
            }
            Presence.Rests -> Foreground.rest(this, isNew)
            Presence.Gone -> Foreground.leave(this)
            null -> Unit
        }
    }

    private fun awaitRound(state: PlayerState) {
        handler.removeCallbacks(round)
        val part = state.repeatedRange?.takeIf { state.isPlaying } ?: return
        val rest = maxOf(Duration.ZERO, part.endInclusive - player.position()) / state.speed.toDouble()
        val _ = handler.postDelayed(round, (rest + WAY_BACK).inWholeMilliseconds)
    }

    private enum class Presence {
        /** Needs the service. */
        Sounds,
        /** Keeps the service for a while, if it has it. */
        Rests,
        Gone,
    }

    /** Null while it is not known: a TV has to see first whether something that opens has pictures. */
    private fun PlayerMoment.presence(): Presence? {
        val status = state.status
        val wantsSound = state.canPause || status is PlaybackStatus.Interrupted
        return when {
            !playsInBackground -> Presence.Gone
            status == PlaybackStatus.Idle && search == null -> Presence.Gone
            wantsSound && context.isTelevision && !state.isReady -> null
            context.isTelevision && state.tracks.video.isNotEmpty() -> Presence.Gone
            wantsSound && !status.isHidden -> Presence.Sounds
            isDismissed -> Presence.Gone
            else -> Presence.Rests
        }
    }

    private val PlaybackStatus.isHidden: Boolean
        get() = this is PlaybackStatus.Interrupted && reason == PauseReason.Background

    internal fun notification(): Notification = notifications.of(checkNotNull(controls), checkNotNull(about))

    /** The viewer has put the notification or the app away. Sound goes on. */
    internal fun dismiss() {
        isDismissed = true
        update()
    }

    // What the viewer wants

    /**
     * Starts the sound. If nobody sees the app, Android has to know the service before: without it, it gives out no sound
     * from version 15 on, and silence from 17 on. If somebody pauses before the service is there, nothing starts.
     */
    internal fun begin(act: () -> Unit) {
        isDismissed = false
        val needsService = playsInBackground && !(context.isTelevision && player.state.value.tracks.video.isNotEmpty())
        if (!needsService) return act()
        val presses = player.moment().presses
        Foreground.begin(this) { if (player.moment().presses == presses) act() }
    }

    /** Asks the library for something and plays it, unless somebody wants something else before the answer is there. */
    internal fun find(what: suspend PlaybackLibrary.() -> PlaybackQueue?) {
        val library = context.library() ?: return
        search?.cancel()
        begin {} // Android permits it only shortly after the button, and the library can take its time
        val before = player.moment()
        // Set before it runs, because it can be over at once.
        val search = scope.launch(start = CoroutineStart.LAZY) {
            val queue = library.ask(what)
            this@PlaybackSession.search = null
            val isWanted = !player.moment().isOtherThan(before)
            if (queue?.current != null && isWanted) begin { player.play(queue) } else update()
        }
        this.search = search
        val _ = search.start()
    }

    /** Whether somebody has chosen, started or paused something since. That the next item has followed is no choice. */
    private fun PlayerMoment.isOtherThan(before: PlayerMoment): Boolean =
        presses != before.presses || jump != before.jump && !hasFollowed

    internal fun stopSearch() {
        val search = search ?: return
        search.cancel()
        this.search = null
        update()
    }

    /** A button of the notification or of a controller, by its name. */
    internal fun press(id: String) {
        when (id) {
            SessionNotification.PLAY -> commands.onPlay()
            SessionNotification.PAUSE -> commands.onPause()
            SessionNotification.PREVIOUS -> commands.onSkipToPrevious()
            SessionNotification.NEXT -> commands.onSkipToNext()
            else -> buttons.ifEmpty { seekButtons }.find { it.id == id }?.press?.invoke(player)
        }
    }

    private companion object {
        /** So long the engine may take for the way back to the start of a part. */
        val WAY_BACK = 100.milliseconds
    }
}

/**
 * Tells [session] of each change as long as somebody has it. A player that nobody has closed ends by itself once nobody
 * can reach it, so nothing in here may hold it. Only a change that waits for the main thread does: it can be the one
 * that starts the service, and without that nobody could stop what plays. Android keeps its own session until [platform]
 * says that it is over.
 */
private fun CoroutineScope.follow(
    changes: Flow<Unit>,
    session: WeakReference<PlaybackSession>,
    context: Context,
    platform: MediaSession,
) {
    val _ = launch {
        session.get()?.update() // at once: a headset that has started the app presses its button right after this
        changes.collect {
            if (session.get()?.update() == null) {
                Foreground.forget(context)
                platform.release()
                cancel()
            }
        }
    }
}

private fun XvpPlayer.play(queue: PlaybackQueue) {
    setShuffled(false)
    setRepeat(queue.repeat)
    play(queue.items, queue.index)
    if (queue.isShuffled) setShuffled(true)
}

private fun Context.launcher(): PendingIntent? {
    val intent =
        packageManager.getLaunchIntentForPackage(packageName)
            ?: packageManager.getLeanbackLaunchIntentForPackage(packageName)
            ?: return null
    return PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE)
}

private val Context.isTelevision: Boolean
    get() {
        val mode = resources.configuration.uiMode and Configuration.UI_MODE_TYPE_MASK
        return mode == Configuration.UI_MODE_TYPE_TELEVISION
    }
