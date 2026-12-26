package com.xvpfoundation.xvp.android

import android.app.Application
import android.content.Context
import android.widget.Toast
import androidx.core.content.ContextCompat
import com.xvpfoundation.xvp.PlayerEvent
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.downloads.Downloads
import com.xvpfoundation.xvp.downloads.DownloadsHost

/** Has what all screens share. The players are not here: each belongs to the screen that shows it. */
class PlayerApplication : Application(), DownloadsHost {
    val library: Library by lazy { Library(this) }

    /** The SDK asks for them here when it goes on without the app. */
    override val downloads: Downloads by lazy { Downloads(this) }

    /** Makes the player of a screen, which also closes it. A test puts its own here. */
    var newPlayer: (Context) -> XvpPlayer = {
        XvpPlayer(it, loader = downloads.loader, resumeStore = library, onEvent = ::hear)
    }

    /** What a player tells besides its state. It calls from a thread of the SDK. */
    fun hear(event: PlayerEvent) {
        if (event !is PlayerEvent.SubtitlesFailed) return
        val text = getString(R.string.no_subtitles, event.file.label)
        ContextCompat.getMainExecutor(this).execute { Toast.makeText(this, text, Toast.LENGTH_LONG).show() }
    }
}
