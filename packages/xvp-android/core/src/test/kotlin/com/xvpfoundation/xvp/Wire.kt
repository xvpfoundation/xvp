package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.media.AudioDeviceInfo
import android.view.Surface
import kotlin.time.Clock
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineDispatcher

/** Stands between a player and its [engine], and hears what the player says. */
@OptIn(InternalXvpApi::class)
internal open class Wire(private val engine: PlayerEngine) : PlayerEngine() {

    /** What the player has said, in this order. It guards itself, because the player can speak on any thread. */
    val said = ArrayList<Said>()

    /** What is open at the engine, as the player says. */
    val open: Open?
        get() =
            said.fold(null as Open?) { open, word ->
                when {
                    word is Open -> word
                    word is Update -> open?.copy(media = word.media)
                    word is Send && word.command is Command.Follow -> prepared(word.command.item)
                    word == Close || word == Send(Command.Close) -> null
                    else -> open
                }
            }

    private fun prepared(item: Int): Open =
        said.filterIsInstance<Prepare>().last { it.opening.item == item }.let { Open(it.media, it.opening) }

    sealed interface Said

    data class Open(val media: Media, val opening: Opening) : Said

    data class Prepare(val media: Media, val opening: Opening) : Said

    data class Update(val media: Media) : Said

    data class Send(val command: Command) : Said

    data class Play(val wish: Int, val isPlaying: Boolean) : Said

    data class Prefer(val preferences: PlaybackPreferences, val view: ViewSize?) : Said

    data class Show(val surface: Surface?) : Said

    data object Close : Said

    /** The commands of one kind. */
    inline fun <reified T : Command> commands(): List<T> =
        synchronized(said) { said.mapNotNull { (it as? Send)?.command as? T } }

    private fun hear(said: Said) {
        synchronized(this.said) { this.said += said }
    }

    override val dispatcher: CoroutineDispatcher
        get() = engine.dispatcher

    override val timeSource: TimeSource.WithComparableMarks
        get() = engine.timeSource

    override val clock: Clock
        get() = engine.clock

    override fun start(listener: Listener) = engine.start(listener)

    override fun open(media: Media, opening: Opening) {
        hear(Open(media, opening))
        engine.open(media, opening)
    }

    override fun prepare(media: Media, opening: Opening) {
        hear(Prepare(media, opening))
        engine.prepare(media, opening)
    }

    override fun update(media: Media) {
        hear(Update(media))
        engine.update(media)
    }

    override fun send(command: Command) {
        hear(Send(command))
        engine.send(command)
    }

    override fun setPlaying(wish: Int, isPlaying: Boolean) {
        hear(Play(wish, isPlaying))
        engine.setPlaying(wish, isPlaying)
    }

    override fun prefer(preferences: PlaybackPreferences, view: ViewSize?) {
        hear(Prefer(preferences, view))
        engine.prefer(preferences, view)
    }

    override fun position(number: Int): Long = engine.position(number)

    override fun loaded(): Loaded = engine.loaded()

    override fun statistics(): PlaybackStatistics = engine.statistics()

    override fun show(surface: Surface?) {
        hear(Show(surface))
        engine.show(surface)
    }

    override fun setAudioDevice(device: AudioDeviceInfo?) = engine.setAudioDevice(device)

    override fun setPlaysInBackground(allowed: Boolean) = engine.setPlaysInBackground(allowed)

    override suspend fun name(media: Media): String? = engine.name(media)

    override suspend fun artwork(media: Media): Bitmap? = engine.artwork(media)

    override suspend fun bitmap(cover: News.Cover): Bitmap? = engine.bitmap(cover)

    override suspend fun bitmap(picture: News.Preview.Picture): Bitmap? = engine.bitmap(picture)

    override fun describe(): String = engine.describe()

    override fun close() {
        hear(Close)
        engine.close()
    }

    override suspend fun awaitClosed() = engine.awaitClosed()
}
