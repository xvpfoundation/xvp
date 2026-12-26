package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.media.AudioDeviceInfo
import android.view.Surface
import kotlin.time.Clock
import kotlin.time.Duration
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineDispatcher

/**
 * What a player plays with. The player has the rules: what the viewer wants, what follows after an item, what an app
 * reads. An engine does what needs media or Android: it loads, decodes and shows, and knows whether the device lets it
 * play.
 *
 * Every function can be called from any thread. The player holds its lock during most calls, so a function returns at
 * once unless it says otherwise, and never calls the [Listener] before it returns.
 */
@InternalXvpApi
public abstract class PlayerEngine internal constructor() {

    /**
     * Hears what the engine has to say. [onNews], [onFailed], [onRecovered] and [onUseless] come one after the other, in
     * the order in which things happened. So do the others, on another thread perhaps.
     */
    internal interface Listener {

        /** Everything but failures, and but what the engine does by itself, such as [News.Fetch]. */
        fun onNews(news: News)

        /**
         * The item is over. A [News.Status] with the same number follows.
         *
         * @param number the last command that was carried out, see [News.Status]
         */
        fun onFailed(item: Int, number: Int, error: XvpException)

        /** Something failed, and the item plays on without it. */
        fun onRecovered(item: Int, error: XvpException)

        /** Nobody can read a file with subtitles, see [News.Useless]. */
        fun onUseless(news: News.Useless, error: XvpException)

        /** Something holds playback for now, or nothing does any more. The engine has stopped already, and goes on by itself. */
        fun onHeld(reason: PauseReason?)

        /**
         * The device has put an end to the wish to play. The engine has stopped already.
         *
         * @param wish the call of [setPlaying] that it ends. A later one still counts
         */
        fun onStopped(wish: Int, reason: PauseReason)

        /** The device of [setAudioDevice] is gone, and Android chooses again. */
        fun onAudioDeviceLost()
    }

    /** Where the work for the player runs that can take a while, such as that of a [ResumeStore]. */
    internal abstract val dispatcher: CoroutineDispatcher

    /** Goes on while the device sleeps. */
    internal abstract val timeSource: TimeSource.WithComparableMarks

    /** Knows the date. */
    internal abstract val clock: Clock

    /** Comes once, before all others. */
    internal abstract fun start(listener: Listener)

    /**
     * Opens an item in place of the one before. If it was [prepare]d with the same [Opening.item], it starts at once.
     *
     * @param opening has everything but [Opening.file], [Opening.date] and [Opening.wishes]
     */
    internal abstract fun open(media: Media, opening: Opening)

    /** This item comes next. It replaces the one that came next until now. */
    internal abstract fun prepare(media: Media, opening: Opening)

    /** The open item stays the same, but has another title, address or other headers now. */
    internal abstract fun update(media: Media)

    /** All commands but [Command.Open], [Command.Prepare] with an item, [Command.Play], [Command.Pause] and [Command.Prefer]. */
    internal abstract fun send(command: Command)

    /**
     * The viewer wants to play, or no longer. Whether it does play depends on the device, too.
     *
     * @param wish counts the calls
     */
    internal abstract fun setPlaying(wish: Int, isPlaying: Boolean)

    /** @param view how many pixels the place for the pictures has. Null if nobody knows */
    internal abstract fun prefer(preferences: PlaybackPreferences, view: ViewSize?)

    /** Where the open item is, in nanoseconds. [Native.UNKNOWN] while the command with [number] is not carried out. */
    internal abstract fun position(number: Int): Long

    /** What is loaded of the open item, and where an ad is. */
    internal abstract fun loaded(): Loaded

    /** How the open item went so far. What only the player knows is left out: the delay, new connections, the decoders. */
    internal abstract fun statistics(): PlaybackStatistics

    /**
     * Shows the pictures there from now on. Returns when nobody draws on the last surface any more, which takes up to half
     * a second. So the player holds no lock here.
     */
    internal abstract fun show(surface: Surface?)

    internal abstract fun setAudioDevice(device: AudioDeviceInfo?)

    internal abstract fun setPlaysInBackground(allowed: Boolean)

    /** What the file of the media is called on this device, without its ending. Null if it is no such file. */
    internal abstract suspend fun name(media: Media): String?

    /** The picture of [Media.artwork]. Null if there is none, or none that can be read. */
    internal abstract suspend fun artwork(media: Media): Bitmap?

    /** Makes a bitmap of a [News.Cover]. */
    internal abstract suspend fun bitmap(cover: News.Cover): Bitmap?

    /** Makes a bitmap of a [News.Preview]. */
    internal abstract suspend fun bitmap(picture: News.Preview.Picture): Bitmap?

    /** Some lines for [XvpPlayer.report]. */
    internal abstract fun describe(): String

    /** Ends everything behind the back of the caller. The [Listener] hears nothing any more. */
    internal abstract fun close()

    /** Returns when nothing is left. */
    internal abstract suspend fun awaitClosed()
}

/** The size of a place for pictures, in pixels. */
internal data class ViewSize(val width: Int, val height: Int)

/** What [PlayerEngine.loaded] knows. */
internal class Loaded(
    /** In order, and without overlaps. */
    val parts: List<ClosedRange<Duration>> = emptyList(),
    /** How far the ad is. Null if there is none. */
    val adPosition: Duration? = null,
)
