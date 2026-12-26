package com.xvpfoundation.xvp

import android.content.Context
import android.util.Log
import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull

/** What an engine has said about the open item, and about playback. */
internal data class Heard(
    val item: Int = 0,
    val phase: News.Status.Phase? = null,
    /** The command that the phase belongs to. */
    val number: Int = 0,
    val ready: Int = 0,
    val offer: News.Offer? = null,
    val sound: Int? = null,
    val picture: Int? = null,
    val subtitles: Int? = null,
    val cues: List<EngineCue> = emptyList(),
    val timeline: News.Timeline? = null,
    val about: News.About? = null,
    val cover: News.Cover? = null,
    val preview: News.Preview? = null,
    val size: News.PictureSize? = null,
    val decoders: Map<Lane, String> = emptyMap(),
    val failure: XvpException? = null,
    val recovered: List<XvpException> = emptyList(),
    /** Files with subtitles that nobody can read, by their place. */
    val useless: Map<Int, XvpException> = emptyMap(),
    val hold: PauseReason? = null,
    val stop: Pair<Int, PauseReason>? = null,
    val hasLostDevice: Boolean = false,
)

/** Plays something with a real engine, as the player of the API does, and remembers what the engine says. */
@OptIn(InternalXvpApi::class)
internal class TestPlayer(
    audio: AudioOptions = AudioOptions(),
    loader: MediaLoader = MediaLoader.System,
    context: Context = InstrumentationRegistry.getInstrumentation().targetContext,
) : PlayerEngine.Listener, AutoCloseable {

    val engine = NativeEngine(context, audio, loader)

    /** Everything, in its order. */
    val all = CopyOnWriteArrayList<Any>()

    private val heard = MutableStateFlow(Heard())
    private var number = 0
    private var wish = 0

    val now: Heard
        get() = heard.value

    init {
        engine.start(this)
    }

    /** Opens it and says its number. */
    @IgnorableReturnValue
    fun open(media: Media, plays: Boolean = true, change: Opening.() -> Opening = { this }): Int {
        val item = ++number
        heard.update { Heard(item, hold = it.hold, stop = it.stop) }
        setPlaying(plays)
        engine.open(media, opening(media, item).change())
        return item
    }

    @IgnorableReturnValue
    fun open(uri: String, plays: Boolean = true): Int = open(Media(uri), plays)

    private fun opening(media: Media, item: Int) =
        Opening(
            item = item,
            address = media.uri,
            backups = media.backups,
            start = media.clip?.start ?: media.start,
            end = media.clip?.endInclusive?.takeIf { it.isFinite() },
            scripts = media.subtitles.map { Opening.Script(it.uri, it.label, it.language, it.isForced, it.isCaptions) },
        )

    @IgnorableReturnValue
    fun setPlaying(isPlaying: Boolean): Int {
        engine.setPlaying(++wish, isPlaying)
        return wish
    }

    @IgnorableReturnValue
    fun seek(to: Duration): Int {
        engine.send(Command.Seek(++number, to))
        return number
    }

    /** Null as long as the last command is not carried out. */
    val position: Duration?
        get() = engine.position(number).takeIf { it != Native.UNKNOWN }?.nanoseconds

    /** Waits until playback has got there. Nobody tells that, so this looks again and again. */
    suspend fun awaitPosition(at: Duration, patience: Duration = 10.seconds) {
        val isThere = withTimeoutOrNull(patience) { while ((position ?: Duration.ZERO) < at) delay(10.milliseconds) }
        checkNotNull(isThere) { "Not at $at within $patience, but at $position: $now" }
    }

    /** Waits until all of this is so. */
    @IgnorableReturnValue
    suspend fun await(what: String, patience: Duration = 10.seconds, isSo: Heard.() -> Boolean): Heard =
        try {
            withTimeout(patience) { heard.first { it.isSo() } }
        } catch (_: TimeoutCancellationException) {
            throw AssertionError("Not $what within $patience, but $now")
        }

    @IgnorableReturnValue
    suspend fun awaitReady(number: Int = this.number): Heard = await("ready") { ready == number }

    @IgnorableReturnValue
    suspend fun awaitPhase(phase: News.Status.Phase, patience: Duration = 10.seconds): Heard =
        await("$phase", patience) { this.phase == phase }

    override fun onNews(news: News) {
        note(news)
        heard.update { if (news.item == it.item) it.after(news) else it }
    }

    private fun Heard.after(news: News): Heard =
        when (news) {
            is News.Status -> copy(phase = news.phase, number = news.number)
            is News.Ready -> copy(ready = news.number)
            is News.Offer -> copy(offer = news)
            is News.Chosen if news.lane == Lane.Sound -> copy(sound = news.choice)
            is News.Chosen -> copy(picture = news.choice)
            is News.SubtitlesOn -> copy(subtitles = news.choice)
            is News.Cues -> copy(cues = news.cues)
            is News.Timeline -> copy(timeline = news)
            is News.About -> copy(about = news)
            is News.Cover -> copy(cover = news)
            is News.Preview -> copy(preview = news)
            is News.PictureSize -> copy(size = news)
            is News.Decoder -> copy(decoders = decoders + (news.lane to news.name))
            else -> this
        }

    override fun onFailed(item: Int, number: Int, error: XvpException) {
        note("failed $item $number $error")
        heard.update { if (item == it.item) it.copy(failure = error) else it }
    }

    override fun onRecovered(item: Int, error: XvpException) {
        note("recovered $item $error")
        heard.update { if (item == it.item) it.copy(recovered = it.recovered + error) else it }
    }

    override fun onUseless(news: News.Useless, error: XvpException) {
        note("useless $news $error")
        heard.update { if (news.item == it.item) it.copy(useless = it.useless + (news.script to error)) else it }
    }

    override fun onHeld(reason: PauseReason?) {
        note("held $reason")
        heard.update { it.copy(hold = reason) }
    }

    override fun onStopped(wish: Int, reason: PauseReason) {
        note("stopped $wish $reason")
        heard.update { it.copy(stop = wish to reason) }
    }

    override fun onAudioDeviceLost() {
        note("lost the device")
        heard.update { it.copy(hasLostDevice = true) }
    }

    private fun note(what: Any) {
        Log.i("XVPTest", what.toString().take(300))
        all += what
    }

    override fun close(): Unit = engine.close()
}
