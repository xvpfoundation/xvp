@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.session

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.media.MediaDescription
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import com.xvpfoundation.xvp.Ad
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerMoment
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.Progress
import kotlin.time.Duration

/**
 * What a controller shows and offers. The position is not in here, because everybody counts it on alone: it is sent only
 * with something else of this, and [jump] is another one after each seek.
 */
internal data class Controls(
    val state: Int,
    val speed: Float,
    val actions: Long,
    val buttons: List<SessionButton.Face>,
    val index: Int,
    val jump: Int,
    /** The place in an ad starts at zero, so a new one has to be sent as well. */
    val ad: Ad?,
    val error: String?,
) {
    fun at(progress: Progress): PlaybackState =
        PlaybackState.Builder()
            .setState(state, progress.place, speed)
            .setBufferedPosition(progress.since(progress.bufferedUntil))
            .setActions(actions)
            .setActiveQueueItemId(index.toLong())
            .setErrorMessage(error)
            .apply { buttons.forEach { addCustomAction(it.id, it.label, it.icon) } }
            .build()
}

/** @param own the buttons of the app */
internal fun PlayerMoment.controls(context: Context, own: List<SessionButton>): Controls {
    val status = state.status
    val buttons =
        when {
            state.queue.current == null -> emptyList()
            own.isNotEmpty() -> own
            else -> seekButtons.takeIf { canSeek && state.queue.items.size == 1 }.orEmpty()
        }
    return Controls(
        state =
            when (status) {
                PlaybackStatus.Idle -> PlaybackState.STATE_NONE
                PlaybackStatus.Playing -> PlaybackState.STATE_PLAYING
                PlaybackStatus.Loading,
                PlaybackStatus.Buffering,
                is PlaybackStatus.Reconnecting -> PlaybackState.STATE_BUFFERING
                is PlaybackStatus.Interrupted,
                is PlaybackStatus.Paused -> PlaybackState.STATE_PAUSED
                PlaybackStatus.Ended -> PlaybackState.STATE_STOPPED
                is PlaybackStatus.Failed -> PlaybackState.STATE_ERROR
            },
        // During a seek the clock stands still for a moment, and controllers have to wait with it.
        speed = if (state.isPlaying && !state.isSeeking) state.speed else 0f,
        actions = actions(context.hasLibrary),
        buttons = buttons.map { it.face(context, state) },
        index = state.queue.index,
        jump = jump,
        ad = state.ad,
        error = state.error?.userMessage(context),
    )
}

@SuppressLint("InlinedApi") // an older Android passes on what it does not know
private fun PlayerMoment.actions(hasLibrary: Boolean): Long {
    val play = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PLAY_PAUSE
    var actions = 0L
    if (hasLibrary) actions = play or PlaybackState.ACTION_PLAY_FROM_MEDIA_ID or PlaybackState.ACTION_PLAY_FROM_SEARCH
    if (state.queue.current == null) return actions
    actions = actions or play or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_STOP
    if (canSeek) actions = actions or PlaybackState.ACTION_SEEK_TO or ACTION_REWIND_FORWARD
    if (state.ad == null && !state.isLive) actions = actions or PlaybackState.ACTION_SET_PLAYBACK_SPEED
    if (state.queue.items.size > 1) {
        actions = actions or PlaybackState.ACTION_SKIP_TO_PREVIOUS or PlaybackState.ACTION_SKIP_TO_QUEUE_ITEM
        actions = actions or ACTION_SET_REPEAT_MODE or ACTION_SET_SHUFFLE_MODE
    }
    if (state.queue.next != null) actions = actions or PlaybackState.ACTION_SKIP_TO_NEXT
    return actions
}

private const val ACTION_REWIND_FORWARD = PlaybackState.ACTION_REWIND or PlaybackState.ACTION_FAST_FORWARD

/** For an app that has none of its own. */
internal val seekButtons = listOf(SessionButton.seekBack(), SessionButton.seekForward())

/** A live window moves on all the time, so a bar of Android cannot show it. */
private val PlayerMoment.canSeek: Boolean
    get() = !state.isLive && state.ad == null && progress.length != null

/** How long the bar is. */
private val Progress.length: Duration?
    get() = (range.endInclusive - range.start).takeIf { it.isPositive() && it.isFinite() }

/** Where the thumb of a bar is, in milliseconds. */
internal val Progress.place: Long
    get() =
        when {
            adPosition != null -> adPosition!!.inWholeMilliseconds
            liveEdge != null -> PlaybackState.PLAYBACK_POSITION_UNKNOWN
            else -> since(position)
        }

/** For Android each item starts at zero, also a clip. */
private fun Progress.since(position: Duration): Long = maxOf(Duration.ZERO, position - range.start).inWholeMilliseconds

/** What plays, for the lock screen and for cars. */
internal data class About(
    val id: String?,
    val title: String?,
    val artist: String?,
    val album: String?,
    /** Two pictures are the same only if they are one object. */
    val artwork: Bitmap?,
    /** In milliseconds. Null hides the bar. */
    val duration: Long?,
) {
    fun toMetadata(): MediaMetadata =
        MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_MEDIA_ID, id)
            .putString(MediaMetadata.METADATA_KEY_TITLE, title)
            .putString(MediaMetadata.METADATA_KEY_ARTIST, artist)
            .putString(MediaMetadata.METADATA_KEY_ALBUM, album)
            .putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, artwork)
            .putLong(MediaMetadata.METADATA_KEY_DURATION, duration ?: -1)
            .build()
}

internal fun PlayerMoment.about(): About {
    val metadata = state.metadata
    // What a radio plays now is of more use than its name, which moves to the second line.
    val song = metadata.tags["StreamTitle"]?.takeIf { it.isNotBlank() }
    val ad = state.ad
    val duration = if (ad != null) ad.duration else progress.length.takeIf { !state.isLive }
    return About(
        id = state.media?.publicId,
        title = song ?: metadata.title,
        artist = if (song == null) metadata.artist else metadata.title ?: metadata.artist,
        album = metadata.album,
        artwork = metadata.artwork,
        duration = duration?.inWholeMilliseconds,
    )
}

/** The queue as cars and watches list it. Null if there is nothing to choose. */
internal fun PlayerState.lines(): List<MediaSession.QueueItem>? =
    queue.items
        .takeIf { it.size > 1 }
        ?.mapIndexed { index, media ->
            val description =
                MediaDescription.Builder().setMediaId(media.publicId).setTitle(media.title).setSubtitle(media.artist).build()
            MediaSession.QueueItem(description, index.toLong())
        }

/** An address can carry a token, and other apps can read this. */
private val Media.publicId: String?
    get() = id.takeIf { it != uri }

// The class of Android has no word for these. AndroidX and Media3 send them like this, and so do cars and voice commands.

internal const val ACTION_SET_REPEAT_MODE = 1L shl 18
internal const val ACTION_SET_SHUFFLE_MODE = 1L shl 21
