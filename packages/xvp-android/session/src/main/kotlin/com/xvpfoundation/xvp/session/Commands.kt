package com.xvpfoundation.xvp.session

import android.content.Intent
import android.media.session.MediaSession
import android.os.Bundle
import android.view.KeyEvent
import com.xvpfoundation.xvp.Repeat
import java.lang.ref.WeakReference
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

/**
 * What others ask for: the lock screen, headsets, watches, cars, and an assistant that hears words. It hangs on the
 * session of Android, which outlives a [PlaybackSession] that nobody has closed. So it must not hold that one.
 */
internal class Commands(session: PlaybackSession) : MediaSession.Callback() {
    private val session = WeakReference(session)

    private inline fun tell(command: PlaybackSession.() -> Unit) {
        session.get()?.command()
    }

    /**
     * The one button of a headset. With it, Android pauses only what plays. What waits for media would go on waiting, and
     * be heard later.
     */
    override fun onMediaButtonEvent(mediaButtonIntent: Intent): Boolean {
        val key = mediaButtonIntent.key?.takeIf { it.action == KeyEvent.ACTION_DOWN && it.repeatCount == 0 }
        val isToggle = key?.keyCode == KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE || key?.keyCode == KeyEvent.KEYCODE_HEADSETHOOK
        val isWaiting = session.get()?.player?.state?.value?.isWaiting == true
        if (!isToggle || !isWaiting) return super.onMediaButtonEvent(mediaButtonIntent)
        onPause()
        return true
    }

    override fun onPlay(): Unit = tell {
        if (player.state.value.queue.current == null) find { lastPlayed() } else begin { player.play() }
    }

    override fun onPause(): Unit = tell {
        stopSearch()
        player.pause()
    }

    /** The queue stays, so that "play" goes on from here. */
    override fun onStop(): Unit = tell {
        onPause()
        dismiss()
    }

    override fun onSkipToNext(): Unit = tell { player.next() }

    override fun onSkipToPrevious(): Unit = tell { player.previous() }

    override fun onFastForward(): Unit = tell { player.seekBy(10.seconds) }

    override fun onRewind(): Unit = tell { player.seekBy(-10.seconds) }

    override fun onSeekTo(pos: Long): Unit = tell {
        val progress = player.progress()
        if (progress.liveEdge == null) player.seekTo(progress.range.start + pos.milliseconds)
    }

    override fun onSetPlaybackSpeed(speed: Float): Unit = tell {
        if (speed.isFinite() && speed > 0) player.setSpeed(speed)
    }

    /** Whoever chooses a line wants to hear it. */
    override fun onSkipToQueueItem(id: Long): Unit = tell {
        begin {
            player.skipTo(id.toInt())
            player.play()
        }
    }

    override fun onPlayFromMediaId(mediaId: String?, extras: Bundle?): Unit = tell {
        if (mediaId != null) find { if (mediaId == LibraryService.RECENT) lastPlayed() else queue(mediaId) }
    }

    /** No words are there if somebody has only said "play music". */
    override fun onPlayFromSearch(query: String?, extras: Bundle?): Unit = tell {
        find { if (query.isNullOrBlank()) lastPlayed() else search(query).find { !it.isFolder }?.let { queue(it.id) } }
    }

    override fun onCustomAction(action: String, extras: Bundle?): Unit = tell {
        when (action) {
            SET_REPEAT_MODE ->
                when (extras?.getInt(REPEAT_MODE)) {
                    0 -> player.setRepeat(Repeat.Off)
                    1 -> player.setRepeat(Repeat.One)
                    2, 3 -> player.setRepeat(Repeat.All)
                }
            SET_SHUFFLE_MODE -> player.setShuffled(extras?.getInt(SHUFFLE_MODE) in 1..2)
            else -> press(action)
        }
    }

    // How AndroidX and Media3 say what the class of Android has no word for. The numbers are those of AndroidX.
    private companion object {
        const val SET_REPEAT_MODE = "android.support.v4.media.session.action.SET_REPEAT_MODE"
        const val REPEAT_MODE = "android.support.v4.media.session.action.ARGUMENT_REPEAT_MODE"
        const val SET_SHUFFLE_MODE = "android.support.v4.media.session.action.SET_SHUFFLE_MODE"
        const val SHUFFLE_MODE = "android.support.v4.media.session.action.ARGUMENT_SHUFFLE_MODE"
    }
}
