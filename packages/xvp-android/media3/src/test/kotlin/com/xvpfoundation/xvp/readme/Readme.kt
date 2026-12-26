package com.xvpfoundation.xvp.readme

import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import com.xvpfoundation.xvp.DelicateXvpApi
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.media3.asMedia3Player

// The code of the README, word for word. Nothing runs it, but it has to compile.

class PlaybackService : MediaSessionService() {
    private lateinit var player: XvpPlayer
    private lateinit var session: MediaSession

    @OptIn(DelicateXvpApi::class)
    override fun onCreate() {
        super.onCreate()
        player = XvpPlayer(this).apply { setPlaysInBackground(true) }
        session = MediaSession.Builder(this, player.asMedia3Player()).build()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession = session

    override fun onDestroy() {
        session.release()
        session.player.release()
        player.close()
        super.onDestroy()
    }
}
