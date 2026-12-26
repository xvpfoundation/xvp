package com.xvpfoundation.xvp.session

import android.app.PendingIntent
import android.content.ComponentName
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Handler
import android.view.KeyEvent
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowMediaController
import org.robolectric.shadows.ShadowMediaSession

/** What Android gets of a session. Robolectric itself throws that away. */
@Implements(MediaSession::class)
class SeenSession : ShadowMediaSession() {
    /** Each one that was sent. */
    val states = mutableListOf<PlaybackState>()
    val metadata = mutableListOf<MediaMetadata>()
    var queue: List<MediaSession.QueueItem>? = null
        private set

    var isListening = false
        private set

    var isReleased = false
        private set

    /** Who hears the headset when the app is not running. */
    var receiver: ComponentName? = null
        private set

    private var callback: MediaSession.Callback? = null

    @Implementation
    fun setPlaybackState(state: PlaybackState) {
        states += state
    }

    @Implementation
    fun setMetadata(metadata: MediaMetadata) {
        this.metadata += metadata
    }

    @Implementation
    fun setQueue(queue: List<MediaSession.QueueItem>?) {
        this.queue = queue
    }

    @Implementation
    fun setActive(active: Boolean) {
        isListening = active
    }

    @Implementation
    fun release() {
        isReleased = true
    }

    @Implementation(minSdk = 31)
    fun setMediaButtonBroadcastReceiver(receiver: ComponentName?) {
        this.receiver = receiver
    }

    @Implementation
    fun setMediaButtonReceiver(intent: PendingIntent?) {
        receiver = intent?.let { shadowOf(it).savedIntent.component }
    }

    @Implementation
    fun setCallback(callback: MediaSession.Callback?, handler: Handler?) {
        this.callback = callback
    }

    @Implementation
    fun getController(): MediaController {
        val controller = Shadow.newInstanceOf(MediaController::class.java)
        Shadow.extract<Keys>(controller).callback = callback
        return controller
    }

    /** Hands the "play" of a headset to the session. */
    @Implements(MediaController::class)
    class Keys : ShadowMediaController() {
        internal var callback: MediaSession.Callback? = null

        @Implementation
        fun dispatchMediaButtonEvent(key: KeyEvent): Boolean {
            if (key.keyCode == KeyEvent.KEYCODE_MEDIA_PLAY && key.action == KeyEvent.ACTION_DOWN) callback?.onPlay()
            return true
        }
    }
}
