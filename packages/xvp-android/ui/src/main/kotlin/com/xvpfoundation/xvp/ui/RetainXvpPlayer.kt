@file:JvmName("RetainXvpPlayerKt")

package com.xvpfoundation.xvp.ui

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.retain.RetainObserver
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalInspectionMode
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.Metadata
import com.xvpfoundation.xvp.PlaybackQueue
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.SubtitleFile
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes

/**
 * A player for this place in the composition, with [media] open from the first frame on.
 *
 * It survives a rotation. Where the viewer was, whether they had paused and the subtitles that they have added also
 * survive the end of the process, or a row that has left a list, and then the place counts more than [Media.start] and
 * [playing]. The player closes when it leaves the composition for good. A [media] with another [Media.id] is opened in the same player, any other change is taken over.
 *
 * @param media what to play. Null as long as you do not know it, for example until your server has answered. The player
 *   then keeps what it has, so a film goes on while your screen loads its data again after a rotation
 * @param playing whether it should play. Playback follows each change of this value, and the viewer can pause and play
 *   in between. A pager passes `page == current`, and a list does the same
 * @param create makes the player, once. The context is that of the application
 */
@Composable
public fun retainXvpPlayer(
    media: Media?,
    playing: Boolean = false,
    create: (Context) -> XvpPlayer = { XvpPlayer(it) },
): XvpPlayer = retainPlayer(remember(media) { media?.let(::listOf) }, index = 0, playing, create) { open(it) }

/**
 * The same with a queue that begins at [index]. When [items] change, the queue changes as with [XvpPlayer.updateQueue].
 *
 * @param items the queue. Null as long as you do not know it, and the player keeps what it has. An empty list says that
 *   there is nothing to play, and stops it
 */
@Composable
public fun retainXvpPlayer(
    items: List<Media>?,
    index: Int = 0,
    playing: Boolean = false,
    create: (Context) -> XvpPlayer = { XvpPlayer(it) },
): XvpPlayer = retainPlayer(items, index, playing, create) { new -> updateQueue { new } }

/** @param change what to do with a list that is another one than before */
@Composable
private fun retainPlayer(
    items: List<Media>?,
    index: Int,
    playing: Boolean,
    create: (Context) -> XvpPlayer,
    change: XvpPlayer.(List<Media>) -> Unit,
): XvpPlayer {
    // The preview of a screen has neither network nor decoders.
    if (LocalInspectionMode.current) {
        return remember(items, index) { previewOf(PlaybackQueue(items.orEmpty(), index)) }
    }
    val app = LocalContext.current.applicationContext
    val last = rememberSaveable(saver = LastPlace.Saver) { LastPlace() }
    // It opens the media here, because after the composition would be too late for the first frame.
    val retained = retain { RetainedPlayer(create(app)).apply { follow(items, index, playing, last, change) } }
    SideEffect {
        last.player = retained
        retained.follow(items, index, playing, last, change)
    }
    return retained.player
}

private class RetainedPlayer(val player: XvpPlayer) : RetainObserver {
    /** Those of the app. */
    var items = emptyList<Media>()
        private set

    /** What the app wants. */
    var playing = false
        private set

    /**
     * Does what has changed, and only that. After a rotation nothing has, so the viewer's own pause counts.
     *
     * @param items null if the app does not know them
     */
    fun follow(
        items: List<Media>?,
        index: Int,
        playing: Boolean,
        last: LastPlace,
        change: XvpPlayer.(List<Media>) -> Unit,
    ) {
        val new = items ?: this.items
        if (this.items.isEmpty() && new.isNotEmpty()) {
            begin(new, index, playing, last)
        } else {
            if (new != this.items) player.change(new)
            if (playing != this.playing) if (playing) player.play() else player.pause()
        }
        if (new.isNotEmpty()) last.id = null // from here on the player itself knows the place
        this.items = new
        this.playing = playing
    }

    private fun begin(items: List<Media>, index: Int, playing: Boolean, last: LastPlace) {
        // An item can be there twice.
        val isWhereItWas = items.getOrNull(last.index)?.id == last.id
        val place = if (isWhereItWas) last.index else items.indexOfFirst { it.id == last.id }
        val isBack = place >= 0
        if (isBack) {
            player.open(items.mapIndexed { at, it -> if (at == place) last.of(it) else it }, place)
        } else {
            player.open(items, index)
        }
        if (last.choice.takeIf { isBack } ?: playing) player.play()
    }

    override fun onRetired() = player.close()

    override fun onUnused() = player.close()

    override fun onRetained() = Unit

    override fun onEnteredComposition() = Unit

    override fun onExitedComposition() = Unit
}

/**
 * Where the viewer was when the process ended. Without an [id] nobody knows.
 *
 * @property subtitles the files that the viewer has added
 * @property choice whether it played, if the viewer wanted something else than the app. Otherwise the app says it
 *   again: a row that has left a list was paused by the app, and plays when it is back
 */
private class LastPlace(
    var id: String? = null,
    val index: Int = 0,
    val position: Duration? = null,
    val choice: Boolean? = null,
    val subtitles: List<SubtitleFile> = emptyList(),
) {
    /** Says where the viewer is when Android saves the screen. Nobody asks it before. */
    var player: RetainedPlayer? = null

    /** The same media as the viewer has left it. */
    fun of(media: Media): Media =
        media.copy(start = position, subtitles = (media.subtitles + subtitles).distinct())

    companion object {
        val Saver =
            Saver<LastPlace, Any>(
                save = { last ->
                    // An empty player still waits for the list of the app, and then the last place counts.
                    val place = last.player?.let(::of) ?: last
                    place.id?.let {
                        val position = place.position?.inWholeMilliseconds
                        arrayListOf(it, place.index, position, place.choice, ArrayList(place.subtitles))
                    }
                },
                restore = { saved ->
                    val (id, index, position, choice, subtitles) = saved as List<*>
                    LastPlace(
                        id = id as String,
                        index = index as Int,
                        position = (position as Long?)?.milliseconds,
                        choice = choice as Boolean?,
                        subtitles = (subtitles as List<*>).filterIsInstance<SubtitleFile>(),
                    )
                },
            )

        private fun of(retained: RetainedPlayer): LastPlace? {
            val player = retained.player
            val state = player.state.value
            val media = state.media ?: return null
            // A live stream has gone on, and what has ended starts over.
            val isGone = state.isLive || state.status == PlaybackStatus.Ended
            val position = if (isGone) null else player.position()
            val choice = state.canPause.takeIf { it != retained.playing }
            // The app says its own ones again, perhaps with other addresses.
            val known = retained.items.find { it.id == media.id }?.subtitles.orEmpty()
            return LastPlace(media.id, state.queue.index, position, choice, media.subtitles - known.toSet())
        }
    }
}

private fun previewOf(queue: PlaybackQueue): XvpPlayer {
    val media = queue.current
    val state =
        PlayerState(
            status = PlaybackStatus.Paused(),
            queue = queue,
            metadata = Metadata(title = media?.title, artist = media?.artist, album = media?.album),
            duration = 10.minutes,
            isReady = true,
        )
    return if (media == null) PreviewXvpPlayer(PlayerState()) else PreviewXvpPlayer(state)
}
