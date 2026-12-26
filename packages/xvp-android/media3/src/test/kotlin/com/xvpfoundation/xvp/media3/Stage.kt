@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import android.os.Looper
import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.Player.PositionInfo
import androidx.media3.common.Timeline
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.toJavaDuration
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import org.robolectric.Shadows.shadowOf

/**
 * A player for Media3 on a simulated player of XVP, with the clock of [scope]. [heard] is what an app hears from it, in
 * the words of the constants of Media3.
 */
internal class Stage(private val scope: TestScope, catalog: (Media) -> SimulatedMedia = { SimulatedMedia() }) {
    val simulation = PlayerSimulation(scope, catalog = catalog)
    val xvp = simulation.player
    val player: Player =
        Media3Player(
            xvp,
            Looper.getMainLooper(),
            scope.testScheduler.timeSource,
            StandardTestDispatcher(scope.testScheduler),
        )
    val heard = ArrayList<String>()

    init {
        player.addListener(Ear(heard))
    }

    /** Lets time go by. The looper has its turn after each [step], as it has on a device. */
    @OptIn(ExperimentalCoroutinesApi::class)
    fun pass(time: Duration, step: Duration = 10.milliseconds) {
        var left = time
        while (left.isPositive()) {
            val next = minOf(left, step)
            scope.testScheduler.advanceTimeBy(next)
            scope.testScheduler.runCurrent()
            // A session has the clock of the device.
            shadowOf(Looper.getMainLooper()).idleFor(next.toJavaDuration())
            left -= next
        }
    }

    /** What has happened up to now reaches the app. */
    fun settle() {
        scope.testScheduler.runCurrent()
        shadowOf(Looper.getMainLooper()).idle()
    }

    /** What the app has heard since it asked the last time. */
    @IgnorableReturnValue
    fun news(): List<String> = heard.toList().also { heard.clear() }

    /** Opens these in the way of Media3, and waits until the first one is there. */
    fun open(vararg ids: String, plays: Boolean = true) {
        player.setMediaItems(ids.map(::item))
        player.prepare()
        player.playWhenReady = plays
        pass(1.seconds)
        heard.clear()
    }
}

internal fun item(id: String): MediaItem =
    MediaItem.Builder().setMediaId(id).setUri("https://example.com/$id.mp4").build()

/** The IDs of the whole list. */
internal val Player.ids: List<String>
    get() = List(mediaItemCount) { getMediaItemAt(it).mediaId }

/**
 * Writes down what a listener hears. Only what every film changes again and again is left out: metadata and commands.
 */
private class Ear(private val heard: MutableList<String>) : Player.Listener {
    override fun onTimelineChanged(timeline: Timeline, reason: Int) {
        val isUpdate = reason == Player.TIMELINE_CHANGE_REASON_SOURCE_UPDATE
        heard += "timeline " + if (isUpdate) "SOURCE_UPDATE" else "PLAYLIST_CHANGED"
    }

    override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
        heard += "item ${mediaItem?.mediaId} ${listOf("REPEAT", "AUTO", "SEEK", "PLAYLIST_CHANGED")[reason]}"
    }

    override fun onPositionDiscontinuity(oldPosition: PositionInfo, newPosition: PositionInfo, reason: Int) {
        val names = listOf("AUTO_TRANSITION", "SEEK", "SEEK_ADJUSTMENT", "SKIP", "REMOVE", "INTERNAL", "SILENCE_SKIP")
        heard += "${names[reason]} from ${oldPosition.place()} to ${newPosition.place()}"
    }

    private fun PositionInfo.place(): String {
        val ad = if (adGroupIndex < 0) "" else " ad $adIndexInAdGroup"
        return "${mediaItem?.mediaId}$ad ${(positionMs / 100) / 10.0}"
    }

    override fun onPlaybackStateChanged(playbackState: Int) {
        heard += listOf("IDLE", "BUFFERING", "READY", "ENDED")[playbackState - 1]
    }

    override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
        val name =
            when (reason) {
                Player.PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST -> "USER_REQUEST"
                Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_FOCUS_LOSS -> "AUDIO_FOCUS_LOSS"
                Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_BECOMING_NOISY -> "AUDIO_BECOMING_NOISY"
                else -> "$reason"
            }
        heard += "playWhenReady $playWhenReady $name"
    }

    override fun onPlaybackSuppressionReasonChanged(playbackSuppressionReason: Int) {
        heard += "suppression $playbackSuppressionReason"
    }

    override fun onIsPlayingChanged(isPlaying: Boolean) {
        heard += "isPlaying $isPlaying"
    }

    override fun onIsLoadingChanged(isLoading: Boolean) {
        heard += "isLoading $isLoading"
    }

    override fun onPlayerErrorChanged(error: PlaybackException?) {
        heard += "error ${error?.errorCodeName}"
    }

    override fun onPlayerError(error: PlaybackException) {
        heard += "failed ${error.errorCodeName}"
    }

    override fun onTracksChanged(tracks: Tracks) {
        heard += "tracks ${tracks.groups.size}"
    }

    override fun onVideoSizeChanged(videoSize: VideoSize) {
        heard += "video ${videoSize.width}x${videoSize.height}"
    }

    override fun onRepeatModeChanged(repeatMode: Int) {
        heard += "repeat $repeatMode"
    }

    override fun onShuffleModeEnabledChanged(shuffleModeEnabled: Boolean) {
        heard += "shuffle $shuffleModeEnabled"
    }

    override fun onRenderedFirstFrame() {
        heard += "first frame"
    }

    override fun onSurfaceSizeChanged(width: Int, height: Int) {
        heard += "surface ${width}x$height"
    }

    override fun onCues(cueGroup: CueGroup) {
        heard += "cues ${cueGroup.cues.map { it.text }}"
    }
}
