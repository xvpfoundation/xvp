@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import android.os.Looper
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.SimpleBasePlayer
import androidx.media3.common.TrackSelectionParameters
import androidx.media3.common.VideoSize
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.UnstableApi
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import com.xvpfoundation.xvp.Cue
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.PauseReason
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerMoment
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.Repeat
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.XvpPlayer
import java.lang.ref.WeakReference
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.launch

/**
 * An [XvpPlayer] in the words of Media3. A command goes to the player at once and is done when it returns, so none is
 * ever pending. What the player does by itself, or what somebody does with it on another thread, arrives on the looper
 * in turn.
 *
 * The player has the truth, and this class keeps only what the player has no word for. In Media3 a list waits for
 * `prepare`, see [Parked], and what has ended or failed does not play before a seek or `prepare`.
 */
@kotlin.OptIn(InternalXvpApi::class)
internal class Media3Player(
    private val player: XvpPlayer,
    looper: Looper,
    private val time: TimeSource = TimeSource.Monotonic,
    background: CoroutineDispatcher = Dispatchers.Default,
) : SimpleBasePlayer(looper) {
    private val scope = CoroutineScope(LooperDispatcher(looper) + SupervisorJob())
    private val entries = Entries()
    private val selection = Selection(player)
    private val titles = Titles(scope, background, ::update)
    private val screen = Screen(player, scope, ::update)

    private var isReleased = false

    /** What Media3 shows while the player is empty. */
    private var parked: Parked? = null

    /** Whether `prepare` was called without a list. The next one opens at once then. */
    private var isPreparedEmpty = false

    /** Why it does not play until the next `prepare`. */
    private var failure: PlaybackException? = null

    /** Whether a list has just been opened. Where it begins is no seek. */
    private var isOpening = false

    /** What Media3 shows now. */
    private var moment: Moment? = null

    private var playlistMetadata = MediaMetadata.EMPTY
    private var groups = TrackGroups(player.state.value.tracks)
    private var cues = emptyList<Cue>()
    private var cueGroup = cues.cueGroup()

    /** The jump whose first picture Media3 has heard of. A seek can be over before anybody has seen that it was one. */
    private var pictured: Int? = null

    /** Whether the app has just named another place for the pictures. */
    private var isScreenNew = false

    init {
        // Somebody who only listens does not hold this. It ends together with the player then, and not before.
        player.companions += this
        scope.follow(player.change, WeakReference(this))
    }

    internal fun update() {
        if (!isReleased) invalidateState()
    }

    // What Media3 reads

    override fun getState(): State {
        val before = moment
        if (isReleased && before != null) return before.state
        val now = player.moment()
        follow(now.state)
        val moment = moment(now, before)
        this.moment = moment
        isOpening = false
        return moment.state
    }

    /** Takes over what somebody has done with the player itself. */
    private fun follow(state: PlayerState) {
        if (state.status != PlaybackStatus.Idle) {
            parked = null
            isPreparedEmpty = false
        }
        // The player is empty and has nothing to mix, but it knows whether to.
        parked = parked?.shuffled(state.queue.isShuffled)
        if (parked == null) failure = failureOf(state.status)
    }

    private fun failureOf(status: PlaybackStatus): PlaybackException? {
        val error = (status as? PlaybackStatus.Failed)?.error ?: return null
        return failure?.takeIf { it.cause === error } ?: error.playbackException()
    }

    private fun moment(now: PlayerMoment, before: Moment?): Moment {
        before?.freeze()
        val state = now.state
        val progress = now.progress
        val parked = parked
        if (state.tracks !== groups.tracks) groups = TrackGroups(state.tracks)
        val list = parked?.entries ?: entries.of(state.queue, before?.entry?.uid)
        val index = parked?.index ?: state.queue.index
        val entry = list.getOrNull(index)
        if (entry != null && parked == null) entry.details = details(entry, now)
        if (before?.entry !== entry) before?.entry?.leave()
        val start = entry?.start ?: Duration.ZERO
        val length = entry?.details?.length
        val ad = state.ad.takeIf { entry != null }
        val isMoving = state.isPlaying && !state.isSeeking
        // As soon as something has changed, the player is somewhere else, and Media3 does not know it yet.
        fun ask(position: () -> Duration?) = if (player.change.value == now.number) position() else null
        val speed = if (isMoving && ad == null) state.speed else 0f
        val adSpeed = if (isMoving && ad != null) 1f else 0f // It has a speed of its own.
        val content =
            if (parked != null) LivePosition(time, parked.position ?: Duration.ZERO, length, 0f) { null }
            else
                LivePosition(time, progress.position.after(start), length, speed) {
                    ask { player.position().after(start) }
                }
        val adPosition =
            LivePosition(time, progress.adPosition ?: Duration.ZERO, ad?.duration, adSpeed) {
                ask { player.progress().adPosition }
            }

        val builder = before?.state?.buildUpon() ?: State.Builder()
        val playlist = list.map { it.data() }
        if (before == null || playlist != before.playlist) builder.setPlaylist(playlist)
        val playbackState = playbackState(state, entry)
        val moment = Moment(playlist, entry, now, content, adPosition)
        val reason = if (isOpening) null else before?.jump(moment, list)
        if (reason == null) builder.clearPositionDiscontinuity()
        else builder.setPositionDiscontinuity(reason, (if (ad == null) content else adPosition).get())
        builder
            .setCurrentMediaItemIndex(if (entry == null) C.INDEX_UNSET else index)
            .setPlaybackState(playbackState)
            .setIsLoading(playbackState == STATE_BUFFERING)
            .setPlayerError(failure)
            .setPlayWhenReady(now.wantsToPlay, state.reason())
            .setPlaybackSuppressionReason(
                if (state.status is PlaybackStatus.Interrupted) PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS
                else PLAYBACK_SUPPRESSION_REASON_NONE
            )
            .setRepeatMode(state.queue.repeat.mode())
            .setShuffleModeEnabled(state.queue.isShuffled)
            .setPlaybackParameters(PlaybackParameters(state.speed))
            .setVolume(if (state.isMuted) 0f else state.volume)
            .setUnmuteVolume(state.volume)
            .setPlaylistMetadata(playlistMetadata)
            .setTrackSelectionParameters(selection.parameters(state, groups))
            .setVideoSize(state.videoSize?.run { VideoSize(width, height) } ?: VideoSize.UNKNOWN)
            .setCurrentCues(cueGroup(now.cues))
            .setSurfaceSize(screen.size)
            .setNewlyRenderedFirstFrame(hasNewPicture(now))
            .setCurrentAd(if (ad == null) C.INDEX_UNSET else 0, ad?.index ?: C.INDEX_UNSET)
            .setContentPositionMs(content)
            .setAdPositionMs(adPosition)
            .setAdBufferedPositionMs(adPosition)
            .setAvailableCommands(
                commands(entry != null, ad != null, state.isLive, index, list.lastIndex, state.queue.repeat)
            )
        if (parked == null && entry != null) {
            builder.setContentBufferedPositionMs { player.progress().bufferedUntil.after(start).inWholeMilliseconds }
            builder.setTotalBufferedDurationMs {
                player.progress().run { bufferedUntil - position }.inWholeMilliseconds
            }
        } else {
            builder.setContentBufferedPositionMs(content).setTotalBufferedDurationMs(PositionSupplier.ZERO)
        }
        return moment.also { it.state = builder.build() }
    }

    private fun details(entry: Entry, now: PlayerMoment): Details {
        val state = now.state
        val range = now.progress.range.takeIf { it.endInclusive > it.start }
        return Details(
            item = entry.item,
            // An item that has played before is as long as it was.
            range = range ?: entry.details.range.takeIf { !entry.details.isLive },
            isLive = state.isLive,
            liveEdge = now.progress.liveEdge,
            startDate = now.progress.startDate.takeIf { state.isLive },
            tracks = groups.media3,
            metadata = titles.of(entry.item, state.metadata),
            ad = state.ad,
            adAt = if (state.ad == null) Duration.ZERO else now.progress.position,
        )
    }

    private fun playbackState(state: PlayerState, entry: Entry?): Int =
        when {
            parked != null -> STATE_IDLE
            entry == null -> if (isPreparedEmpty) STATE_ENDED else STATE_IDLE
            state.isSeeking -> STATE_BUFFERING
            else ->
                when (state.status) {
                    PlaybackStatus.Idle,
                    is PlaybackStatus.Failed -> STATE_IDLE
                    PlaybackStatus.Ended -> STATE_ENDED
                    PlaybackStatus.Playing -> STATE_READY
                    is PlaybackStatus.Paused,
                    is PlaybackStatus.Interrupted -> if (state.isReady) STATE_READY else STATE_BUFFERING
                    PlaybackStatus.Loading,
                    PlaybackStatus.Buffering,
                    is PlaybackStatus.Reconnecting -> STATE_BUFFERING
                }
        }

    private fun cueGroup(cues: List<Cue>): CueGroup {
        if (cues !== this.cues) {
            this.cues = cues
            cueGroup = cues.cueGroup()
        }
        return cueGroup
    }

    private fun hasNewPicture(now: PlayerMoment): Boolean {
        val isThere = screen.hasPicture && now.state.isReady && !now.state.isSeeking
        if (!screen.hasPicture) pictured = null
        if (isScreenNew || !isThere || pictured == now.jump) return false
        pictured = now.jump
        return true
    }

    // What Media3 commands

    override fun handleSetPlayWhenReady(playWhenReady: Boolean): ListenableFuture<*> = command {
        player.wish(playWhenReady)
    }

    override fun handlePrepare(): ListenableFuture<*> = command {
        val state = player.state.value
        val waiting = parked
        when {
            waiting != null -> open(waiting)
            // It goes on where it was, and a live stream where it is live.
            state.error != null -> open(Parked(entries.of(state.queue, moment?.entry?.uid), state.queue.index))
            state.status == PlaybackStatus.Idle -> isPreparedEmpty = true
        }
    }

    override fun handleStop(): ListenableFuture<*> = command {
        isPreparedEmpty = false
        park()
    }

    override fun handleRelease(): ListenableFuture<*> = command {
        isReleased = true
        player.companions -= this
        scope.cancel()
        screen.close()
        moment?.freeze()
    }

    override fun handleSetMediaItems(
        mediaItems: List<MediaItem>,
        startIndex: Int,
        startPositionMs: Long,
    ): ListenableFuture<*> = command {
        val list = mediaItems.map(::Entry)
        val isThere = startIndex in list.indices
        val index = if (isThere) startIndex else 0
        val position = startPositionMs.position().takeIf { isThere || startIndex == C.INDEX_UNSET }
        if (isPrepared) return@command startOver(list, index, position)
        // What has failed makes place, and its error stays until `prepare`.
        park()
        parked = Parked(list, index, position)
    }

    // Another thread can have made the list shorter since Media3 looked at it, so no index is sure to be there.

    override fun handleAddMediaItems(index: Int, mediaItems: List<MediaItem>): ListenableFuture<*> = edit { list ->
        list.take(index) + mediaItems.map(::Entry) + list.drop(index)
    }

    override fun handleMoveMediaItems(fromIndex: Int, toIndex: Int, newIndex: Int): ListenableFuture<*> = edit { list ->
        val rest = list.take(fromIndex) + list.drop(toIndex)
        rest.take(newIndex) + list.take(toIndex).drop(fromIndex) + rest.drop(newIndex)
    }

    override fun handleReplaceMediaItems(
        fromIndex: Int,
        toIndex: Int,
        mediaItems: List<MediaItem>,
    ): ListenableFuture<*> = edit { list ->
        val old = list.take(toIndex).drop(fromIndex)
        val new = mediaItems.mapIndexed { index, item ->
            old.getOrNull(index)?.replacedBy(item.media(), item) ?: Entry(item)
        }
        list.take(fromIndex) + new + list.drop(toIndex)
    }

    override fun handleRemoveMediaItems(fromIndex: Int, toIndex: Int): ListenableFuture<*> = edit { list ->
        list.take(fromIndex) + list.drop(toIndex)
    }

    override fun handleSeek(mediaItemIndex: Int, positionMs: Long, seekCommand: Int): ListenableFuture<*> = command {
        if (mediaItemIndex == C.INDEX_UNSET) return@command
        // It does not try again before `prepare`.
        if (player.state.value.error != null) park()
        val waiting = parked
        val position = positionMs.position()
        when {
            waiting == null -> goTo(mediaItemIndex, position)
            mediaItemIndex in waiting.entries.indices -> parked = waiting.at(mediaItemIndex, position)
        }
    }

    override fun handleSetRepeatMode(repeatMode: Int): ListenableFuture<*> = command {
        player.setRepeat(
            when (repeatMode) {
                REPEAT_MODE_ONE -> Repeat.One
                REPEAT_MODE_ALL -> Repeat.All
                else -> Repeat.Off
            }
        )
    }

    override fun handleSetShuffleModeEnabled(shuffleModeEnabled: Boolean): ListenableFuture<*> = command {
        player.setShuffled(shuffleModeEnabled)
    }

    override fun handleSetPlaybackParameters(playbackParameters: PlaybackParameters): ListenableFuture<*> = command {
        // Voices always keep their pitch.
        player.setSpeed(playbackParameters.speed)
    }

    override fun handleSetVolume(volume: Float, volumeOperationType: Int): ListenableFuture<*> = command {
        when (volumeOperationType) {
            C.VOLUME_OPERATION_TYPE_MUTE -> player.setMuted(true)
            C.VOLUME_OPERATION_TYPE_UNMUTE -> player.setMuted(false)
            else -> {
                player.setVolume(volume)
                player.setMuted(false)
            }
        }
    }

    override fun handleSetPlaylistMetadata(playlistMetadata: MediaMetadata): ListenableFuture<*> = command {
        this.playlistMetadata = playlistMetadata
    }

    override fun handleSetTrackSelectionParameters(
        trackSelectionParameters: TrackSelectionParameters
    ): ListenableFuture<*> = command {
        selection.select(trackSelectionParameters, player.state.value, groups)
    }

    override fun handleSetVideoOutput(videoOutput: Any): ListenableFuture<*> = command {
        pictured = null
        screen.show(videoOutput)
        // A view of Media3 sets its surface first and listens then, and it hides the video until it hears of a picture.
        isScreenNew = true
        val _ =
            scope.launch {
                isScreenNew = false
                update()
            }
    }

    override fun handleClearVideoOutput(videoOutput: Any?): ListenableFuture<*> = command { screen.clear(videoOutput) }

    // How commands reach the player

    private inline fun command(block: () -> Unit): ListenableFuture<*> {
        // Perhaps somebody has opened something else, and the news of it still waits for the looper.
        follow(player.state.value)
        block()
        return Futures.immediateVoidFuture()
    }

    private val isPrepared: Boolean
        get() {
            val state = player.state.value
            return parked == null && state.error == null && (state.status != PlaybackStatus.Idle || isPreparedEmpty)
        }

    /** The player gives everything back, and what it had waits for `prepare`. */
    private fun park() {
        val now = player.moment()
        val state = now.state
        if (state.status == PlaybackStatus.Idle) return
        failure = failureOf(state.status)
        val list = entries.of(state.queue, moment?.entry?.uid)
        val index = state.queue.index
        val position = now.progress.position.after(list[index].start)
        // The same place of a live window is somewhere else later. And what has never begun can want to begin elsewhere.
        val isPlace = !state.isLive && (state.isReady || position.isPositive())
        val given = now.given.map(list::get).takeIf { state.queue.isShuffled }
        player.empty()
        parked = Parked(list, index, position.takeIf { isPlace }, wasOpen = true, given)
    }

    /** Opens a new list. An item that has the ID of the one that plays goes on in XVP, and begins anew in Media3. */
    private fun startOver(list: List<Entry>, index: Int, position: Duration?) {
        val before = player.state.value
        val old = before.media
        val new = list.getOrNull(index)?.media
        val isSame = old != null && old.id == new?.id
        val goesOn = isSame && old.uri == new.uri && old.clip == new.clip
        if (isSame && !goesOn) player.empty()
        open(Parked(list, index, position))
        if (!goesOn || position != null || parked != null) return
        // The place that the app names is another one in a queue that is mixed.
        if (before.isLive) player.seekToLive() else player.skipTo(player.state.value.queue.index)
    }

    /** Without a position the item begins where it wants to, or where it was if it is still there. */
    private fun open(list: Parked) {
        isOpening = true
        parked = null
        failure = null
        entries.expect(list.entries)
        if (list.entries.isEmpty()) {
            player.empty()
            isPreparedEmpty = true
            return
        }
        player.open(list.entries.map { it.media }, list.index, list.places)
        if (player.moment().isClosed) {
            // An app that waits has to hear that.
            val error = XvpException.Internal("The XvpPlayer is closed.")
            failure = PlaybackException(error.message, error, PlaybackException.ERROR_CODE_FAILED_RUNTIME_CHECK)
            parked = list
        } else if (list.position != null) {
            player.seekTo(list.entries[list.index].start + list.position)
        }
    }

    private fun goTo(index: Int, position: Duration?) {
        val state = player.state.value
        val entry = entries.of(state.queue, moment?.entry?.uid).getOrNull(index) ?: return
        val isHere = index == state.queue.index
        when {
            position == null && isHere && state.isLive -> player.seekToLive()
            position == null -> player.skipTo(index)
            else -> {
                if (!isHere) player.skipTo(index)
                player.seekTo(entry.start + position)
            }
        }
    }

    private fun edit(change: (List<Entry>) -> List<Entry>): ListenableFuture<*> = command {
        // It does not try again before `prepare`.
        if (player.state.value.error != null) park()
        val waiting = parked
        when {
            waiting != null -> parked = waiting.edited(change)
            isPreparedEmpty -> open(Parked(change(emptyList())))
            player.state.value.status == PlaybackStatus.Idle -> parked = Parked(change(emptyList()))
            else -> {
                val wants = player.moment().wantsToPlay
                player.updateQueue { queue ->
                    val changed = change(entries.of(queue, moment?.entry?.uid))
                    entries.expect(changed)
                    changed.map { it.media }
                }
                if (player.state.value.status == PlaybackStatus.Idle) {
                    // It is empty now, and still prepared.
                    isPreparedEmpty = true
                    player.wish(wants)
                }
            }
        }
    }
}

/**
 * Tells [player] of each change as long as somebody has it. A player that nobody has closed ends by itself once nobody
 * can reach it, so nothing in here may hold it.
 */
private fun CoroutineScope.follow(change: Flow<Long>, player: WeakReference<Media3Player>) {
    val _ = launch { change.collect { player.get()?.update() ?: cancel() } }
}

/** A live window can have moved on past the place of the viewer. */
private fun Duration.after(start: Duration): Duration = maxOf(Duration.ZERO, this - start)

private fun Long.position(): Duration? = takeIf { it != C.TIME_UNSET }?.milliseconds

private fun Repeat.mode(): Int =
    when (this) {
        Repeat.Off -> Player.REPEAT_MODE_OFF
        Repeat.One -> Player.REPEAT_MODE_ONE
        Repeat.All -> Player.REPEAT_MODE_ALL
    }

/** Why it plays or does not, for Media3. */
private fun PlayerState.reason(): Int =
    when ((status as? PlaybackStatus.Paused)?.reason) {
        PauseReason.OtherApp,
        PauseReason.NotAllowed -> Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_FOCUS_LOSS
        PauseReason.Disconnected -> Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_BECOMING_NOISY
        else -> Player.PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST
    }
