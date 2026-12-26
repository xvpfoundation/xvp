@file:kotlin.OptIn(DelicateXvpApi::class)

package com.xvpfoundation.xvp.media3

import android.app.Activity
import android.app.Application
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Intent
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.util.UnstableApi
import androidx.media3.session.MediaController
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSession.ControllerInfo
import androidx.media3.session.MediaSession.MediaItemsWithStartPosition
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import com.xvpfoundation.xvp.AudioContent
import com.xvpfoundation.xvp.AudioOptions
import com.xvpfoundation.xvp.DelicateXvpApi
import com.xvpfoundation.xvp.PlaybackPreferences
import com.xvpfoundation.xvp.ResumeStore
import com.xvpfoundation.xvp.XvpPlayer

// The example of the documentation, word for word. The tests of the background play with it.

/** One player for the whole app. Its screens show it, and the service lets it play on without them. */
class PodcastApp : Application() {
    val shows = Shows()
    val player by lazy {
        XvpPlayer(
            this,
            PlaybackPreferences(skipsFailedItems = true),
            AudioOptions(AudioContent.Speech),
            resumeStore = ResumeStore.onDisk(this),
        )
    }
}

/** What is there when nobody sees the app: a notification, the lock screen, and the keys of a headset or a car. */
class PodcastService : MediaSessionService() {
    private val app: PodcastApp
        get() = application as PodcastApp

    private lateinit var session: MediaSession

    override fun onCreate() {
        super.onCreate()
        // This service is in the foreground for as long as something plays. That is what Android asks for.
        app.player.setPlaysInBackground(true)
        val screen = Intent(this, PodcastActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        session =
            MediaSession.Builder(this, app.player.asMedia3Player())
                .setSessionActivity(PendingIntent.getActivity(this, 0, screen, PendingIntent.FLAG_IMMUTABLE))
                .setCallback(Callback(app.shows))
                .build()
    }

    override fun onGetSession(controllerInfo: ControllerInfo): MediaSession = session

    // When the viewer swipes the app away, Media3 lets it go on if it plays, and ends the service if it does not. An
    // app that wants silence then overrides `onTaskRemoved` and calls `pauseAllPlayersAndStopSelf()` there.

    override fun onDestroy() {
        session.player.release()
        session.release()
        app.player.setPlaysInBackground(false)
        super.onDestroy()
    }

    private class Callback(private val shows: Shows) : MediaSession.Callback {

        /** A car or a watch knows only the ID of an episode. */
        override fun onAddMediaItems(
            mediaSession: MediaSession,
            controller: ControllerInfo,
            mediaItems: List<MediaItem>,
        ): ListenableFuture<List<MediaItem>> =
            Futures.immediateFuture(mediaItems.map { shows.episode(it.mediaId) ?: it })

        /** Somebody has pressed "play" on a headset, and nothing is open. The player knows how far it was. */
        @OptIn(UnstableApi::class)
        override fun onPlaybackResumption(
            mediaSession: MediaSession,
            controller: ControllerInfo,
            isForPlayback: Boolean,
        ): ListenableFuture<MediaItemsWithStartPosition> =
            Futures.immediateFuture(MediaItemsWithStartPosition(listOf(shows.last()), 0, C.TIME_UNSET))
    }
}

/** Each screen that can start something connects to the service. Then it is there before the viewer leaves. */
class PodcastActivity : Activity() {
    private lateinit var service: ListenableFuture<MediaController>

    override fun onStart() {
        super.onStart()
        val token = SessionToken(this, ComponentName(this, PodcastService::class.java))
        service = MediaController.Builder(this, token).buildAsync()
    }

    override fun onStop() {
        MediaController.releaseFuture(service)
        super.onStop()
    }
}

/** What there is to hear. */
class Shows {
    fun last(): MediaItem = checkNotNull(episode("1"))

    fun episode(id: String): MediaItem? {
        if (id.toIntOrNull() == null) return null
        val titles = MediaMetadata.Builder().setTitle("Episode $id").setArtist("A show").build()
        val address = "file:///android_asset/Clip.mp4"
        return MediaItem.Builder().setMediaId(id).setUri(address).setMediaMetadata(titles).build()
    }
}
