package com.xvpfoundation.xvp

import android.content.Context
import android.graphics.Bitmap
import android.media.AudioDeviceInfo
import androidx.compose.runtime.annotation.FrequentlyChangingValue
import androidx.compose.runtime.annotation.RememberInComposition
import java.util.concurrent.CopyOnWriteArraySet
import kotlin.time.Duration
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow

/**
 * Plays video and audio. Read [state], call the functions.
 *
 * Every function can be called from any thread. Commands return at once, and neither media nor server nor device makes
 * them throw. [state] shows the wish as soon as a command has returned, and a failure later. A number out of range
 * becomes the nearest one in range. Not-a-number throws [IllegalArgumentException]. A function that you pass to an
 * `update…` command runs on your thread before the command returns, and once more if another thread was faster. So it
 * should only compute.
 *
 * Whoever makes a player closes it. `ViewModel(player)` and `retainXvpPlayer` do it by themselves. After [close] the
 * state is empty, commands do nothing, and the log names the first one.
 */
@OptIn(InternalXvpApi::class)
public class XvpPlayer internal constructor(internal val core: PlayerCore) : AutoCloseable {

    /**
     * Makes an empty player. That is cheap: threads, decoders and the native library come with the first item. A device
     * without a fitting native library gets [XvpException.NativeLibrary] then, and no crash.
     *
     * @param context any context. The player keeps only the application behind it
     * @param preferences what the player chooses languages and qualities by
     * @param audio how its sound gets along with other apps
     * @param loader where bytes come from, except those of files, `content` addresses and assets
     * @param resumeStore remembers where the viewer stopped in each item. Null remembers nothing
     * @param onEvent hears what happened, for statistics. It runs on a thread of the SDK, one event after the other, also
     *   for the last one in [close]. What it throws goes to the log. The player keeps it, so do not let it hold an
     *   activity
     */
    @RememberInComposition
    public constructor(
        context: Context,
        preferences: PlaybackPreferences = PlaybackPreferences(),
        audio: AudioOptions = AudioOptions(),
        loader: MediaLoader = MediaLoader.System,
        resumeStore: ResumeStore? = null,
        onEvent: (PlayerEvent) -> Unit = {},
    ) : this(PlayerCore(NativeEngine(context.applicationContext, audio, loader), preferences, resumeStore, onEvent))

    /** For the simulation and the preview player. */
    @InternalXvpApi public constructor(engine: PlayerEngine) : this(PlayerCore(engine))

    // What there is to read

    /** Everything that changes in steps, all of one moment. */
    public val state: StateFlow<PlayerState>
        get() = core.state

    /** The subtitles to show now, in the order in which to draw them. Empty while nobody speaks. */
    public val cues: StateFlow<List<Cue>>
        get() = core.cues

    /**
     * Where playback is now, or where the last seek goes. Cheap enough to ask for every picture. It is a function because
     * nothing tells you when it changes: read it while drawing or in a callback, not in a composition.
     */
    @FrequentlyChangingValue public fun position(): Duration = core.position()

    /** Position, range and buffer of one moment. */
    @FrequentlyChangingValue public fun progress(): Progress = core.progress()

    /**
     * [progress] now, after each seek and each new item, and whenever the position passes a multiple of [every], which is
     * at least 0.05 s. Silent while nothing moves. Ends when the player is closed.
     */
    public fun progress(every: Duration): Flow<Progress> = core.progress(every)

    // What to play

    /**
     * Opens [media] in place of the queue. Whether it plays stays as it was: a new player shows the first picture and
     * waits for [play].
     *
     * An item with the [Media.id] of the open one is the same item. It goes on where it is and takes over what changed,
     * such as a title or a new address. So it does no harm to call this twice, for example after a rotation. If the item
     * had failed, it is opened again.
     */
    public fun open(media: Media): Unit = open(listOf(media))

    /** Opens [items] at [index] in place of the queue, by the same rules. An empty list is the same as [stop]. */
    public fun open(items: List<Media>, index: Int = 0) {
        ForgottenPlayers.watch(this)
        core.open(items, index, plays = false)
    }

    /** [open] and [play] in one. */
    public fun play(media: Media): Unit = play(listOf(media))

    /** [open] and [play] in one. */
    public fun play(items: List<Media>, index: Int = 0) {
        ForgottenPlayers.watch(this)
        core.open(items, index, plays = true)
    }

    /**
     * Pauses, empties the queue, and gives back decoders, sound, memory and connections. The player can open something
     * new.
     */
    public fun stop(): Unit = core.stop()

    // Playing

    /**
     * Plays as soon as it can. After the end it starts the queue over. After a failure it tries again at the same place.
     * If Android or another app holds the sound now, [PlayerState.status] says so.
     */
    public fun play(): Unit = core.play()

    /** Pauses, and stays paused until somebody calls [play]. */
    public fun pause(): Unit = core.pause()

    /** What one button for both does: pauses if [PlayerState.canPause], and plays otherwise. */
    public fun togglePlay(): Unit = core.togglePlay()

    /**
     * Goes to exactly [position], and plays on or stays paused as before, also from the end. For a chapter or a marker
     * pass its start. Call it as often as a finger moves: the last one counts.
     */
    public fun seekTo(position: Duration): Unit = core.seekTo(position)

    /** Goes forward, or back if [offset] is negative. Quick calls add up. */
    public fun seekBy(offset: Duration): Unit = core.seekBy(offset)

    /** Goes to the live edge. Does nothing if the media is not live. */
    public fun seekToLive(): Unit = core.seekToLive()

    /** Pauses and shows the next picture. */
    public fun stepForward(): Unit = core.step(isForward = true)

    /** Pauses and shows the picture before. */
    public fun stepBack(): Unit = core.step(isForward = false)

    /**
     * Waits until the last command has arrived: the picture of the opened item, the seek or the step is on the screen. If
     * there is nothing to show it on, it is enough that the media is there. Returns false if the item failed, or if the
     * player is empty or closed. Never throws because of the media. Cancelling it only ends the waiting.
     */
    @IgnorableReturnValue
    public suspend fun awaitReady(): Boolean = core.awaitReady()

    // The queue

    /** Goes to the next item. Does nothing at the end, unless the queue repeats. */
    public fun next(): Unit = core.next()

    /** Goes to the start of the item, or in its first three seconds to the item before. */
    public fun previous(): Unit = core.previous()

    /** Goes to the item at [index] of [PlaybackQueue.items]. The current one starts over. */
    public fun skipTo(index: Int): Unit = core.skipTo(index)

    /**
     * Changes the queue in one step, like `MutableStateFlow.update`. The current item goes on without a gap if its
     * [Media.id] is in the new list, at the nearest place if it is there twice. If it is not, the item that came after it
     * is next. An empty player opens the first item. In a shuffled queue the list is the order in which to play, and new
     * items keep their neighbors when [setShuffled] brings the old order back.
     */
    public fun updateQueue(change: (PlaybackQueue) -> List<Media>) {
        ForgottenPlayers.watch(this)
        core.updateQueue(change)
    }

    /** What follows after an item, or after the last one. */
    public fun setRepeat(repeat: Repeat): Unit = core.setRepeat(repeat)

    /** Mixes what comes after the current item, or brings back the order in which the items were given. */
    public fun setShuffled(shuffled: Boolean): Unit = core.setShuffled(shuffled)

    // How to play

    /** How fast to play, from 0.25 to 4. Voices keep their pitch. */
    public fun setSpeed(speed: Float): Unit = core.setSpeed(speed)

    /** The volume from 0 to 1, on top of that of the device. */
    public fun setVolume(volume: Float): Unit = core.setVolume(volume)

    /** Silences the player without touching its volume. A muted player leaves the sound of other apps alone. */
    public fun setMuted(muted: Boolean): Unit = core.setMuted(muted)

    /** Repeats a part of the item, from A to B, of at least 0.1 s. Null plays on. Ends with the item. */
    public fun setRepeatedRange(range: ClosedRange<Duration>?): Unit = core.setRepeatedRange(range)

    /** Plays sound later, or earlier if negative, by up to 0.5 s. For speakers whose delay Android does not know. */
    public fun setAudioDelay(delay: Duration): Unit = core.setAudioDelay(delay)

    /** Changes how the sound sounds, such as `{ it.copy(pitch = 2f) }`. It is heard after about half a second. */
    public fun updateAudioEffects(change: (AudioEffects) -> AudioEffects): Unit = core.updateAudioEffects(change)

    /** Shows subtitles later, or earlier if negative, by up to a minute. Ends with the item. */
    public fun setSubtitleDelay(delay: Duration): Unit = core.setSubtitleDelay(delay)

    /** Plays on this device while it is there. Null leaves the choice to Android. */
    public fun setAudioDevice(device: AudioDeviceInfo?): Unit = core.setAudioDevice(device)

    /**
     * Changes what the player chooses by. It counts at once, also for the item that plays. New languages here end what
     * [selectAudio] or [selectSubtitles] chose.
     */
    public fun updatePreferences(change: (PlaybackPreferences) -> PlaybackPreferences): Unit =
        core.updatePreferences(change)

    // Tracks. One that the item does not have is ignored.

    /** Shows this quality and no other. Null lets the player choose. Ends with the item. */
    public fun selectVideo(track: Track.Video?): Unit = core.selectVideo(track)

    /**
     * Plays this sound. Its language goes to the front of [PlaybackPreferences.audioLanguages], and
     * [PlaybackPreferences.prefersAudioDescription] follows it. So the next items sound alike, and an app that saves
     * [PlayerState.preferences] has remembered what the viewer likes.
     */
    public fun selectAudio(track: Track.Audio): Unit = core.selectAudio(track)

    /**
     * Shows these subtitles, and puts their language into [PlaybackPreferences.subtitles] in the same way. Null switches
     * subtitles off, except for those that everybody should read.
     */
    public fun selectSubtitles(track: Track.Subtitles?): Unit = core.selectSubtitles(track)

    /** Text tracks, in-band caption services and subtitle files that can play alongside the current subtitles. */
    public fun availableSecondSubtitles(): List<Track.Subtitles> = core.availableSecondSubtitles()

    /** Shows a second language as well, for learners. Null removes it. Ends with the item. */
    public fun selectSecondSubtitles(track: Track.Subtitles?): Unit = core.selectSecondSubtitles(track)

    /**
     * Adds a [file] with subtitles to the current item while it plays, such as one that the viewer has picked. A moment
     * later it is in [PlayerState.tracks], and if you [select] it, it is shown as by [selectSubtitles]. The item keeps it
     * in the queue, also if you open the same item again without it. If nobody can read the file,
     * [PlayerEvent.SubtitlesFailed] says why.
     */
    public fun addSubtitles(file: SubtitleFile, select: Boolean = true): Unit = core.addSubtitles(file, select)

    /** Leaves the ads, once [Ad.canSkip]. */
    public fun skipAd(): Unit = core.skipAd()

    // Pictures and sound for the app

    /**
     * Adds a place for the pictures. The newest place gets them. When it closes, the one before gets them back. Views and
     * composables do this for you. Use it for an `ImageReader`, a texture or a second display, and close it when that is
     * gone.
     */
    public fun addOutput(): VideoOutput = core.outputs.add()

    /** The picture on the screen, in the size of the video and without subtitles. Null if there is none or if it is protected. */
    public suspend fun snapshot(): Bitmap? = core.snapshot()

    /** A small picture of [position] for a timeline. Null if there is none. Cancel it when you need another one. */
    public suspend fun thumbnail(position: Duration): Bitmap? = core.thumbnail(position)

    // Looking inside

    /** How the current item went so far. Cheap enough for once a second. */
    public fun statistics(): PlaybackStatistics = core.statistics()

    /**
     * [statistics] now, and again each time [every] has passed and they are different. Silent while nothing happens. Ends
     * when the player is closed.
     */
    public fun statistics(every: Duration): Flow<PlaybackStatistics> = core.statistics(every)

    /** A text for your support: versions, device, decoders and the last errors. No address, header or title. */
    public fun report(): String = core.report()

    /**
     * Whether playback goes on when nobody can see it, which it does not at first. It is not enough alone: the app needs
     * a foreground service of the type `mediaPlayback`, or Android 17 silences the sound. `PlaybackSession` of the
     * artifact `xvp-android-session` has one and calls this for you. With Media3 it is a `MediaSessionService`, and
     * `asMedia3Player` of the artifact `xvp-android-media3`. A player in a window of its own, such as an overlay above
     * other apps, needs this as well if the app runs a foreground service while its activities are gone.
     */
    @DelicateXvpApi public fun setPlaysInBackground(allowed: Boolean): Unit = core.setPlaysInBackground(allowed)

    // For the adapter of Media3

    /**
     * What lives as long as this player, also if nobody else holds it. The core must not know of it: that one ends only
     * after nobody can reach this player any more.
     */
    @InternalXvpApi public val companions: MutableSet<Any> = CopyOnWriteArraySet()

    /** All of one moment. */
    @InternalXvpApi public fun moment(): PlayerMoment = core.moment()

    /** Another number after each change of what [moment] says, also if somebody has taken that back since. */
    @InternalXvpApi
    public val change: StateFlow<Long>
        get() = core.change

    /** The same as [play] and [pause], but an item that has ended or failed stays as it is. */
    @InternalXvpApi public fun wish(plays: Boolean): Unit = core.wish(plays)

    /** The same as [stop], but whether the next item plays stays as it is. */
    @InternalXvpApi public fun empty(): Unit = core.stop(keepsWish = true)

    /**
     * The same as [open], also for a queue that was here before. [given] is its [PlayerMoment.given] then, and nothing is
     * mixed again.
     */
    @InternalXvpApi
    public fun open(items: List<Media>, index: Int, given: List<Int>?) {
        ForgottenPlayers.watch(this)
        core.open(items, index, plays = false, given)
    }

    // The end

    /** Ends the player and returns at once. Its decoders and threads go behind it. A second call does nothing. */
    override fun close() {
        core.close()
        ForgottenPlayers.release(this)
    }

    /** Returns when nothing of a closed player is left: no thread, decoder, open file or connection. */
    public suspend fun awaitClosed(): Unit = core.awaitClosed()
}
