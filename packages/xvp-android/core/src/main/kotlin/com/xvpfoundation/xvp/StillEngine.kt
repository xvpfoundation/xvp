package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.media.AudioDeviceInfo
import android.view.Surface
import kotlin.time.Clock
import kotlin.time.Duration
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers

/** Shows one moment for ever, for previews. It starts nothing, so it also works where there is no Android. */
@InternalXvpApi
public class StillEngine(
    internal val state: PlayerState,
    private val progress: Progress,
    internal val cues: List<Cue>,
) : PlayerEngine() {

    internal val place =
        Place(
            media = progress.media ?: state.media,
            opening = 0,
            goal = progress.position,
            isThere = true,
            range = progress.range,
            liveEdge = progress.liveEdge,
            startDate = progress.startDate,
        )

    override val dispatcher: CoroutineDispatcher
        get() = Dispatchers.Default

    override val timeSource: TimeSource.WithComparableMarks
        get() = TimeSource.Monotonic

    override val clock: Clock
        get() = Clock.System

    override fun position(number: Int): Long = progress.position.inWholeNanoseconds

    override fun loaded(): Loaded = Loaded(progress.buffered, progress.adPosition)

    override fun statistics(): PlaybackStatistics = PlaybackStatistics()

    override fun describe(): String = "Preview"

    // A closed player does not call these, and this one is as good as closed.

    override fun start(listener: Listener): Unit = Unit

    override fun open(media: Media, opening: Opening): Unit = Unit

    override fun prepare(media: Media, opening: Opening): Unit = Unit

    override fun update(media: Media): Unit = Unit

    override fun send(command: Command): Unit = Unit

    override fun setPlaying(wish: Int, isPlaying: Boolean): Unit = Unit

    override fun prefer(preferences: PlaybackPreferences, view: ViewSize?): Unit = Unit

    override fun show(surface: Surface?): Unit = Unit

    override fun setAudioDevice(device: AudioDeviceInfo?): Unit = Unit

    override fun setPlaysInBackground(allowed: Boolean): Unit = Unit

    override suspend fun name(media: Media): String? = null

    override suspend fun artwork(media: Media): Bitmap? = null

    override suspend fun bitmap(cover: News.Cover): Bitmap? = null

    override suspend fun bitmap(picture: News.Preview.Picture): Bitmap? = null

    override fun close(): Unit = Unit

    override suspend fun awaitClosed(): Unit = Unit
}
