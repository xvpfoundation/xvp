package com.xvpfoundation.xvp

import android.content.Context
import android.graphics.Bitmap
import android.media.AudioDeviceInfo
import android.os.Build
import android.os.SystemClock
import android.view.Surface
import kotlin.time.AbstractLongTimeSource
import kotlin.time.Clock
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.DurationUnit
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The engine that plays real media. The [deck] has the player in Rust and all that it loads. This one knows the device
 * and the viewer, and decides with a [Situation] whether it lets the player play.
 *
 * Whatever happens goes through one [turn], in the order in which it happened. Calls that can wait for Android go
 * through another one, [android], in their order as well. Nobody holds a lock during any of that.
 */
@OptIn(InternalXvpApi::class)
internal class NativeEngine(context: Context, private val audio: AudioOptions, private val loader: MediaLoader) :
    PlayerEngine(), Deck.Listener {

    private val context = context.applicationContext

    override val dispatcher: CoroutineDispatcher = Dispatchers.IO

    override val timeSource: TimeSource.WithComparableMarks = BootTime

    override val clock: Clock = Clock.System

    private val turn = Dispatchers.IO.limitedParallelism(1, "xvp.turn")
    private val android = Dispatchers.IO.limitedParallelism(1, "xvp.android")

    /** A mistake in here ends the item, and not the app. */
    private val onMistake: CoroutineExceptionHandler = CoroutineExceptionHandler { _, error ->
        logError("There is a mistake in XVP", error)
        post { deck.giveUp(XvpException.Internal(error.javaClass.name, error)) }
    }
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.IO + onMistake)
    @Volatile private var connection = Connection()
    private val isOnline = MutableStateFlow(true)
    private val files = LocalFiles(this.context)
    private val deck: Deck = Deck(this.context, audio.attributes, loader, files, isOnline, scope, turn, listener = this)
    private val sheets = Sheets()

    @Volatile private var listener: Listener? = null

    // All of these belong to the turn.
    @Volatile private var situation = Situation(audio, isTelevision = this.context.isTelevision)
    private var isPlaying = false
    private var hold: PauseReason? = null
    private var wish = 0
    private var item = 0

    /** What the open item has, and the next one if it has said that already. */
    private val contents = HashMap<Int, Content>()

    /** How the open item is over. Null if it is not. */
    private var end: News.Status.Phase? = null
    private var preferences = PlaybackPreferences()
    private var view: ViewSize? = null
    private var surroundings = Surroundings()
    private var wishes = Wishes()
    private var isWatching = false
    private var hasSurface = false
    private var farewell: Job? = null
    private var headphones: Job? = null
    private var device: Job? = null

    /** Counts the questions for the sound. Words about an older one mean nothing. */
    private var question = 0
    private val focus = AudioFocus(this.context, audio) { number, focus -> post { if (number == question) hear(focus) } }

    init {
        SystemLoader.start(this.context)
    }

    // What the player calls.

    override fun start(listener: Listener) {
        this.listener = listener
        // All of this takes a moment, and somebody who makes a player wants to see something soon.
        post {
            if (Native.failure == null) Decoders.announce(context)
            surroundings = context.readSurroundings()
            choose()
        }
    }

    override fun open(media: Media, opening: Opening) {
        // It can do that while the item is opened. An item on this device does not need it.
        if (Server.of(media.uri)?.scheme in WebLoader.SCHEMES) loader.system?.getReady()
        post { begin(media, opening) }
    }

    private fun begin(media: Media, opening: Opening) {
        watch()
        turnTo(opening.item)
        isPlaying = situation.plays(isPlaying)
        deck.open(media, complete(opening))
        settle()
    }

    override fun prepare(media: Media, opening: Opening): Unit = post { deck.prepare(media, complete(opening)) }

    override fun update(media: Media): Unit = post { deck.update(media) }

    override fun send(command: Command): Unit = post {
        // Whoever goes back from the end wants to go on as before.
        val moves = command is Command.Seek || command is Command.Step
        if (moves && end == News.Status.Phase.Ended) {
            end = null
            change { copy(isOpen = true) }
        }
        if (command is Command.Follow) turnTo(command.item)
        deck.send(command)
        when (command) {
            is Command.Follow -> settle()
            is Command.SetVolume -> change { copy(volume = command.volume) }
            Command.Close -> change { copy(isOpen = false) }
            is Command.Preview -> if (command.position == null) clearSheets()
            else -> Unit
        }
    }

    override fun setPlaying(wish: Int, isPlaying: Boolean): Unit = post {
        this.wish = wish
        situation = situation.copy(wantsToPlay = isPlaying)
        // Whoever presses play during a call wants to know whether that works now.
        val again = situation.copy(focus = Focus.None)
        if (situation.focus == Focus.Held && again.asksForFocus) situation = again
        settle()
    }

    override fun prefer(preferences: PlaybackPreferences, view: ViewSize?): Unit = post {
        this.preferences = preferences
        this.view = view
        choose()
    }

    override fun position(number: Int): Long = deck.player?.position(number) ?: Native.UNKNOWN

    override fun loaded(): Loaded {
        val numbers = deck.player?.progress() ?: return Loaded()
        val parts = numbers.drop(1).chunked(2) { (start, end) -> start.nanoseconds..end.nanoseconds }
        return Loaded(parts, numbers[0].takeIf { it != Native.UNKNOWN }?.nanoseconds)
    }

    override fun statistics(): PlaybackStatistics {
        val numbers = deck.player?.statistics() ?: return PlaybackStatistics()
        // In the order of [Native.statistics].
        val (stalls, waited, speed, memory, ahead) = numbers
        val (shown, dropped, ran) = numbers.drop(5)
        val received = deck.received
        return PlaybackStatistics(
            played = ran.nanoseconds,
            stallCount = stalls.toInt(),
            stallTime = waited.nanoseconds,
            // A disk has a speed as well.
            bandwidth = speed.takeIf { it > 0 && received > 0 },
            receivedBytes = received,
            memoryBytes = memory,
            bufferedAhead = ahead.nanoseconds,
            shownPictures = shown,
            droppedPictures = dropped,
        )
    }

    override fun show(surface: Surface?) {
        deck.show(surface)
        post {
            farewell?.cancel()
            if (surface != null) {
                hasSurface = true
                // The viewer can have been in the settings of the device, and not all of them tell when they change.
                if (situation.hasLostSurface) {
                    surroundings = context.readSurroundings()
                    choose()
                }
                change { copy(hasLostSurface = false) }
            } else if (hasSurface) {
                // Another place can take over, as after a rotation.
                farewell = scope.launch(turn) {
                    delay(700.milliseconds)
                    change { copy(hasLostSurface = true) }
                }
            }
        }
    }

    override fun setAudioDevice(device: AudioDeviceInfo?): Unit = post {
        this.device?.cancel()
        this.device = device?.let {
            hear(context.removals(it)) {
                setAudioDevice(null)
                listener?.onAudioDeviceLost()
            }
        }
        val _ = scope.launch(android) { deck.route(device) }
    }

    override fun setPlaysInBackground(allowed: Boolean): Unit = post { change { copy(playsInBackground = allowed) } }

    override suspend fun name(media: Media): String? = withContext(dispatcher) { files.name(LocalFiles.addressOf(media.uri)) }

    override suspend fun artwork(media: Media): Bitmap? {
        val uri = LocalFiles.addressOf(media.artwork ?: return null)
        val request = MediaRequest(uri, RequestPurpose.Artwork, media.headersFor(uri), mediaId = media.id)
        return withContext(WebLoader.DISPATCHER) {
            try {
                val file = loader.loadAll(request, files)
                if (file.status == 200) decodePicture(file.bytes) else null
            } catch (error: Exception) {
                currentCoroutineContext().ensureActive()
                logDebug("There is no artwork", error)
                null
            }
        }
    }

    override suspend fun bitmap(cover: News.Cover): Bitmap? = withContext(Dispatchers.Default) { decodePicture(cover.image) }

    override suspend fun bitmap(picture: News.Preview.Picture): Bitmap? =
        withContext(Dispatchers.Default) {
            when (picture) {
                is News.Preview.Cell -> sheets.cut(picture)
                is News.Preview.Pixels -> picture.toBitmap()
            }
        }

    override fun describe(): String {
        val (isOnline, isMetered) = connection
        return """
            XVP ${Xvp.version}
            Android ${Build.VERSION.RELEASE} (${Build.VERSION.SDK_INT}), ${Build.MANUFACTURER} ${Build.MODEL}
            Processor: ${Build.SUPPORTED_ABIS.joinToString()}
            Network: ${if (isOnline) "there" else "none"}, ${if (isMetered) "metered" else "not metered"}
            $situation
        """
            .trimIndent()
    }

    override fun close() {
        listener = null
        scope.cancel()
        deck.close()
    }

    override suspend fun awaitClosed() {
        scope.coroutineContext.job.join()
        withContext(dispatcher) { deck.awaitClosed() }
    }

    // What the deck says.

    override fun onNews(news: News) {
        when (news) {
            is News.Offer -> learn(news.item) { Content(news.sounds.isNotEmpty(), news.pictures.isNotEmpty()) }
            // Not every playlist says that there is sound in the pictures.
            is News.Decoder if news.lane == Lane.Sound -> learn(news.item) { copy(hasSound = true) }
            is News.Mute -> learn(news.item) { copy(hasSound = false) }
            else -> Unit
        }
        listener?.onNews(news)
        if (news is News.Status && news.item == item) {
            end = news.phase.takeIf { it == News.Status.Phase.Ended || it == News.Status.Phase.Failed }
            // The listener may have opened the next item by now. The sound of other apps must not come up in between.
            if (end != null) post { if (end != null) change { copy(isOpen = false) } }
        }
    }

    override fun onFailed(item: Int, number: Int, error: XvpException) {
        listener?.onFailed(item, number, error)
    }

    override fun onRecovered(item: Int, error: XvpException) {
        listener?.onRecovered(item, error)
    }

    override fun onUseless(news: News.Useless, error: XvpException) {
        listener?.onUseless(news, error)
    }

    // What follows from it.

    /** This is the open item from now on. */
    private fun turnTo(item: Int) {
        this.item = item
        end = null
        val _ = contents.keys.retainAll(setOf(item))
        situation = situation.copy(isOpen = true).with(contents[item] ?: Content())
    }

    private fun learn(item: Int, update: Content.() -> Content) {
        val content = (contents[item] ?: Content()).update()
        contents[item] = content
        if (item == this.item) change { with(content) }
    }

    private fun post(work: () -> Unit) {
        val _ = scope.launch(turn) { work() }
    }

    private fun <T> hear(flow: Flow<T>, act: (T) -> Unit): Job = scope.launch(turn) { flow.flowOn(android).collect { act(it) } }

    /** Listens to the device, from the first item on. */
    private fun watch() {
        if (isWatching) return
        isWatching = true
        val _ = hear(context.visibility()) { isSeen -> change { copy(isSeen = isSeen) } }
        val _ = hear(context.connection()) {
            connection = it
            if (it.isOnline != isOnline.value) {
                isOnline.value = it.isOnline
                deck.setOnline(it.isOnline)
            }
            choose()
        }
        val _ = hear(context.surroundings()) {
            surroundings = it
            choose()
        }
        val _ = hear(context.shortages()) { deck.send(Command.Rest) }
        val _ = scope.launch(android) {
            try {
                awaitCancellation()
            } finally {
                focus.giveBack()
            }
        }
    }

    private fun complete(opening: Opening): Opening =
        opening.copy(date = clock.now().toEpochMilliseconds().milliseconds, wishes = wishes, plays = isPlaying)

    /** Tells Rust what to choose by, if that is something new. */
    private fun choose() {
        val next = preferences.wishes(surroundings.copy(isMetered = connection.isMetered), view)
        if (next == wishes) return
        wishes = next
        deck.send(Command.Prefer(next))
    }

    private inline fun change(update: Situation.() -> Situation) {
        situation = situation.update()
        settle()
    }

    private fun settle() {
        act()
        tellHold()
    }

    /** Does what follows from the [situation]. */
    private fun act() {
        if (situation.givesFocusBack) giveFocusBack()
        if (situation.asksForFocus) askForFocus()
        val plays = situation.plays(isPlaying)
        if (situation.isOpen && plays != isPlaying) {
            isPlaying = plays
            deck.send(if (plays) Command.Play else Command.Pause)
        }
        val isHeard = audio.pausesWhenUnplugged && situation.isHeard(isPlaying)
        if (isHeard && headphones == null) {
            headphones = hear(context.unplugs()) { stop(PauseReason.Disconnected) }
        } else if (!isHeard) {
            headphones?.cancel()
            headphones = null
        }
    }

    private fun tellHold() {
        if (situation.hold == hold) return
        hold = situation.hold
        listener?.onHeld(hold)
    }

    /** Ends the wish to play. */
    private fun stop(reason: PauseReason) {
        val wantedToPlay = situation.wantsToPlay
        situation = situation.copy(wantsToPlay = false)
        act()
        // Before nothing holds it any more, or it would look for a moment as if it played.
        if (wantedToPlay) listener?.onStopped(wish, reason)
        tellHold()
    }

    private fun askForFocus() {
        situation = situation.copy(focus = Focus.Asked)
        val number = ++question
        val asker = wish
        val _ = scope.launch(android) {
            val answer = focus.ask(number)
            post {
                val isNews = number == question && situation.focus == Focus.Asked
                when {
                    !isNews -> Unit
                    answer != Focus.None -> change { copy(focus = answer) }
                    else -> {
                        giveFocusBack()
                        // Whoever has pressed play again since then gets an answer of their own.
                        if (wish == asker) stop(PauseReason.NotAllowed) else settle()
                    }
                }
            }
        }
    }

    /** Hears that the sound comes or goes. */
    private fun hear(focus: Focus) {
        if (focus != Focus.None) return change { copy(focus = focus) }
        giveFocusBack()
        stop(PauseReason.OtherApp)
    }

    private fun giveFocusBack() {
        situation = situation.copy(focus = Focus.None)
        question++
        val _ = scope.launch(android) { focus.giveBack() }
    }

    private fun clearSheets() {
        val _ = scope.launch { sheets.clear() }
    }
}

/** What there is to hear and to see. Null as long as nobody knows. */
private data class Content(val hasSound: Boolean? = null, val hasPictures: Boolean? = null)

private fun Situation.with(content: Content) = copy(hasSound = content.hasSound, hasPictures = content.hasPictures)

/** Goes on while the device sleeps, which `System.nanoTime` does not. */
private object BootTime : AbstractLongTimeSource(DurationUnit.NANOSECONDS) {
    override fun read(): Long = SystemClock.elapsedRealtimeNanos()
}
