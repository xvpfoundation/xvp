package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.media.AudioDeviceInfo
import kotlin.random.Random
import kotlin.time.Clock
import kotlin.time.ComparableTimeMark
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * All rules of a player: what the viewer wants, what follows after an item, what an app reads. What needs media or
 * Android is the work of the [engine].
 *
 * There is one small lock. Under it a command changes the model and tells the engine what follows from that, so the
 * engine hears everything in the order in which it has happened. What an app sees is made there as well, but shown only
 * when the lock is free again: a collector can run at once, and can call the next command.
 */
@OptIn(InternalXvpApi::class)
internal class PlayerCore(
    private val engine: PlayerEngine,
    private var preferences: PlaybackPreferences = PlaybackPreferences(),
    resumeStore: ResumeStore? = null,
    private val onEvent: (PlayerEvent) -> Unit = {},
    private val interpreter: Interpreter = Interpreter(),
    private val random: Random = Random,
) : PlayerEngine.Listener {

    /** Ends when the app has heard of everything, and nothing waits any more. */
    private val job = SupervisorJob()

    private val scope = CoroutineScope(job + engine.dispatcher)

    /** For what nobody needs once the player is closed. */
    private val waiting = CoroutineScope(SupervisorJob(job) + engine.dispatcher)

    /** Here events come one after the other. */
    private val events = engine.dispatcher.limitedParallelism(1)

    // The model. The lock guards all of it.

    private val lock = Any()
    private var isClosed = false

    /** Whether the log has named a command that came too late. */
    private var isMissed = false

    /** Whether no command can come any more, because nobody has the [XvpPlayer]. */
    @Volatile private var isAbandoned = false

    private var wish = Wish()
    private var hold: PauseReason? = null
    private var order = PlayOrder()

    /** What is open. Null only if the [order] is empty. */
    private var item: OpenItem? = null

    /** What the engine prepares. */
    private var next: OpenItem? = null

    /** Counts the commands that move. An item has the number of the one that opens it. */
    private var numbers = 0

    /** When playback has gone elsewhere last. An item that opens may find out later where it begins. */
    private var moved = now()

    // See [PlayerMoment].
    private var presses = 0
    private var jumps = 0
    private var hasFollowed = false

    /** Counts what the engine was told of the wish to play. */
    private var wishes = 0
    private var isToldToPlay = false

    /** Whether the viewer has just said it, and not only some time ago. */
    private var isNewWish = false

    /** So many items have failed one after the other since the viewer has done something. */
    private var failures = 0

    private var speed = 1f

    /** So much faster it plays than [speed] says, to catch up with another player. See [hurry]. */
    private var haste = 1f
    private var volume = 1f
    private var isMuted = false
    private var audioDelay = Duration.ZERO
    private var audioEffects = AudioEffects()
    private var audioDevice: AudioDeviceInfo? = null

    /** Which place has the pictures, and how large it is. */
    private var output: VideoOutput? = null
    private var view: ViewSize? = null

    private var isSkippingAd = false

    /** The last errors, for [report]. */
    private val errors = ArrayDeque<String>()

    private val resume = resumeStore?.let { ResumeKeeper(it, scope) }

    /** Tells it every ten seconds where the viewer is. */
    private var reminder: Job? = null

    /** Looks again later whether the viewer has to wait. */
    private var patience: Job? = null

    private val thumbnails = Thumbnails(engine, scope, lock)

    // What an app sees

    /** Only who has the lock writes it, and everybody can read it. */
    @Volatile private var place = Place()

    private val screen = Screen()

    val state: StateFlow<PlayerState>
        get() = screen.state

    /** Another number after each change of what [moment] says. */
    val change: StateFlow<Long>
        get() = screen.change

    val cues: StateFlow<List<Cue>>
        get() = screen.cues

    /** Which of the [outputs] shows a picture of the current item. */
    val pictures: StateFlow<VideoOutput?>
        get() = screen.output

    val outputs = VideoOutputs(engine, this)

    /** The time of day. */
    val clock: Clock
        get() = engine.clock

    init {
        engine.start(this)
        if (engine is StillEngine) stand(engine) else change { engine.prefer(preferences, view) }
    }

    /** A preview shows one moment. No command changes it, as if the player was closed. */
    private fun stand(still: StillEngine) {
        synchronized(lock) {
            isClosed = true
            isMissed = true
            place = still.place
            screen.draw(item = null, still.state, still.cues, Motion(), output = null)
            job.cancel()
        }
        publish()
    }

    /** Changes the model, and shows what is different now. */
    private inline fun change(crossinline block: () -> Unit) {
        synchronized(lock) {
            if (isClosed) return
            block()
            look()
        }
        publish()
    }

    /** The same for a command of the app. If it comes too late, the log says so once. */
    private inline fun command(name: String, crossinline block: () -> Unit) {
        val isFirstMissed =
            synchronized(lock) {
                if (isClosed) {
                    !isMissed.also { isMissed = true }
                } else {
                    block()
                    look()
                    false
                }
            }
        if (isFirstMissed) logWarning("$name() does nothing, because the player is closed. Nor does any call after it")
        publish()
    }

    /**
     * The same for a command with a function of the app. That runs without the lock, and once more if somebody else was
     * faster.
     *
     * @param read what the function gets. Each change makes a new object of it
     */
    private inline fun <T : Any, R> update(
        name: String,
        crossinline read: () -> T,
        change: (T) -> R,
        crossinline write: (T, R) -> Unit,
    ) {
        while (true) {
            val before = synchronized(lock) { if (isClosed) null else read() } ?: return command(name) {}
            val after = change(before)
            var isDone = true
            command(name) { if (read() === before) write(before, after) else isDone = false }
            if (isDone) return
        }
    }

    // What to play

    /** @param given the [PlayerMoment.given] of a queue that was here before, so that it is not mixed again */
    fun open(items: List<Media>, index: Int, plays: Boolean, given: List<Int>? = null): Unit =
        command(if (plays) "play" else "open") {
            if (items.isEmpty()) {
                empty()
            } else {
                failures = 0
                val before = order.current
                order = order.replaced(items, index, random, given)
                if (plays) wantToPlay()
                val isSame = order.current?.key === before?.key
                if (isSame) goOn(isAsked = true) else go()
                when {
                    !isSame -> Unit
                    !plays -> leaveEnd()
                    // Whoever chooses what they have seen to its end wants to see it again.
                    item?.let(::isOver) == true -> goTo(order.index)
                }
            }
        }

    /** @param keepsWish whether the next item plays if somebody wants to play now */
    fun stop(keepsWish: Boolean = false): Unit = command("stop") { empty(plays = keepsWish && wish.plays) }

    private fun empty(plays: Boolean = false) {
        leave()
        order = order.emptied()
        item = null
        wish = Wish(plays = plays)
        engine.send(Command.Close)
    }

    /**
     * Opens the current item of the queue, in place of what is open now.
     *
     * @param at null for the place where the item begins, or where the viewer has stopped last time
     * @param before the same item, if it was open already
     * @param playing the number of the item that the engine plays already, because it had to come next
     */
    private fun go(at: Duration? = null, before: OpenItem? = null, playing: Int? = null) {
        val entry = checkNotNull(order.current)
        val last = this.item
        leave()
        moved = now()
        if (before == null) jumped()
        val prepared =
            next?.takeIf { it.key === entry.key && it.media == entry.media && it.error == null && before == null }
        if (prepared != null) next = null
        val item = prepared ?: OpenItem(entry, now(), before?.choices)
        this.item = item
        wish = wish.copy(isOpen = true)
        item.viewing.wish(now())
        item.events.forEach(::tell)
        val opening = item.opening
        when {
            opening != null && opening.item == playing -> goOnWith(item, opening)
            opening != null -> start(item, opening)
            at != null -> found(item, at)
            // The search has begun when the item was the next one.
            item.search != null -> engine.send(Command.Close)
            else -> search(item, last)
        }
        if (item.painter == null) paint(item)
        name(item)
    }

    /**
     * The current item has the same ID as before, but perhaps something else about it is new.
     *
     * @param isAsked whether the app has named this item, and not only some others of the queue
     */
    private fun goOn(isAsked: Boolean) {
        val item = checkNotNull(item)
        val media = checkNotNull(order.current).media
        val before = item.media
        item.media = media
        when {
            // With a new address it may work.
            item.error != null && !hasEnded(item) -> if (isAsked || before != media) reopen()
            before == media -> Unit
            // Now it can begin elsewhere.
            item.search != null -> search(item)
            !item.isOpen -> Unit
            before.goesOnAs(media) -> engine.update(media)
            else -> reopen()
        }
        if (before.artwork != media.artwork) checkNotNull(this.item).let(::paint)
        if (before.uri != media.uri) item.key.name = null
        checkNotNull(this.item).let(::name)
    }

    /** Opens the same item again, where it was or at another place. */
    private fun reopen(to: Duration? = null) {
        val item = checkNotNull(item)
        // Something that has never begun begins where it wanted to.
        val here = if (item.isThere && item.report.isReady) position() else item.goal
        go(to ?: here?.let(item::again), before = item)
    }

    /**
     * Finds out where the [item] begins, and tells the engine.
     *
     * @param last what the viewer has seen before it
     */
    private fun search(item: OpenItem, last: OpenItem? = null) {
        item.search?.cancel()
        val media = item.media
        val start = media.start.takeIf { !item.key.hasEnded }
        // Whoever has the same item twice in a row sees the second one from its beginning. And one that opens again begins
        // where it did.
        val isKnown = last?.media?.id == media.id && (last.key !== item.key || last.opening != null)
        val resume = resume
        if (start != null || isKnown || resume == null) return found(item, start)
        item.search =
            waiting.launch {
                val at = resume.load(media.id)
                change { if (item.search != null) found(item, at?.takeIf { item.media.clip?.contains(it) != false }) }
            }
        // The item before must not go on until then.
        if (item === this.item) engine.send(Command.Close)
    }

    private fun found(item: OpenItem, at: Duration?) {
        item.search?.cancel()
        item.search = null
        item.goal = at
        val opening = item.media.opening(++numbers, at)
        item.opening = opening
        if (item === this.item) start(item, opening) else engine.prepare(item.media, opening)
    }

    /** The engine opens the item, or goes on with it if that is prepared. */
    private fun start(item: OpenItem, opening: Opening) {
        move(item, opening.item)
        engine.open(item.media, opening.copy(plays = wish.plays, rate = rate()))
        // A new player in Rust knows nothing of what was set before.
        if (volume != 1f || isMuted) engine.send(loudness())
        if (audioDelay != Duration.ZERO) engine.send(Command.SetAudioDelay(audioDelay))
        if (audioEffects != AudioEffects()) engine.send(Command.SetEffects(audioEffects))
        item.choices.commands().forEach(engine::send)
    }

    /** The engine has opened the item by itself, and the same player in Rust goes on with it. */
    private fun goOnWith(item: OpenItem, opening: Opening) {
        move(item, ++numbers)
        engine.send(Command.Follow(opening.item, numbers))
    }

    /** A command that moves goes to the engine now. What that says about earlier ones is old from here on. */
    private fun move(item: OpenItem, number: Int) {
        wish = wish.copy(move = number)
        item.report = item.report.moved(number)
        // An item that was prepared has an older number than the last seek in the item before it. So the engine would
        // still answer for that one.
        item.isThere = number == numbers
    }

    /** The viewer goes elsewhere. */
    private fun leave() {
        val item = item ?: return
        save(item)
        finish(item, FinishReason.Left)
        forget(item)
        thumbnails.forget()
    }

    private fun forget(item: OpenItem) {
        item.search?.cancel()
        item.search = null
        item.painter?.cancel()
        item.namer?.cancel()
    }

    /** Lets the engine load what comes next. It begins with that shortly before the end. */
    private fun prepare() {
        val entry = order.following?.takeIf { it != order.index && item?.report?.isReady == true }?.let(order::get)
        val before = next
        if (before?.key === entry?.key && before?.media == entry?.media) return
        before?.let(::forget)
        val item = entry?.let { OpenItem(it, now()) }
        next = item
        if (item == null) engine.send(Command.Prepare(null)) else search(item, last = this.item)
    }

    // Playing

    fun play(): Unit =
        command("play") {
            failures = 0
            wantToPlay()
            val item = item
            when {
                item == null || !isOver(item) -> Unit
                // Something can stand behind the end since then.
                hasEnded(item) -> goTo(order.following ?: 0)
                else -> reopen()
            }
        }

    private fun wantToPlay() {
        if (!wish.plays) item?.viewing?.wish(now())
        wish = wish.copy(plays = true, reason = PauseReason.Requested)
        isNewWish = true
        presses++
    }

    fun pause(): Unit = command("pause") { wantToPause() }

    /** The same as [play] and [pause], but what has ended or failed stays so. */
    fun wish(plays: Boolean): Unit =
        command(if (plays) "play" else "pause") {
            if (plays) {
                failures = 0
                wantToPlay()
                // While it pauses, the end of an item is only the border to the next one.
                if (item?.let(::hasEnded) == true) order.following?.let { goTo(it) }
            } else {
                wantToPause()
            }
        }

    private fun wantToPause() {
        wish = wish.copy(plays = false, reason = PauseReason.Requested)
        presses++
        tellWish()
    }

    /** Tells the engine whether to play, if it does not know. */
    private fun tellWish() {
        val item = item
        val plays = wish.plays && item != null && !isOver(item)
        // Until something is open there is nothing to play. The opening says it then.
        if (plays && !item.isOpen && !isToldToPlay) return
        val isNew = isNewWish
        isNewWish = false
        // What the viewer says now counts more than what another app has done a moment ago.
        if (plays == isToldToPlay && !(plays && isNew)) return
        isToldToPlay = plays
        engine.setPlaying(++wishes, plays)
    }

    /** Whether the item has ended or failed, and nobody has gone elsewhere since. */
    private fun isOver(item: OpenItem): Boolean = item.report.isOver && item.report.move >= wish.move

    private fun hasEnded(item: OpenItem): Boolean = item.report.status == PlaybackStatus.Ended && isOver(item)

    // The state can change in between, but not because of the viewer who has pressed the button.
    fun togglePlay(): Unit = if (screen.drawn.canPause) pause() else play()

    fun seekTo(position: Duration): Unit = command("seekTo") { seek(position) }

    fun seekBy(offset: Duration): Unit = command("seekBy") { seek(position() + offset) }

    fun seekToLive(): Unit = command("seekToLive") { item?.liveEdge?.let { seek(it) } }

    /** @param isSeen whether it is the viewer who goes there */
    private fun seek(position: Duration, isSeen: Boolean = true) {
        val item = item ?: return
        val to = item.nearest(position)
        moved = now()
        when {
            item.error != null || !item.isOpen && isOver(item) -> reopen(to)
            // It begins there, whatever the store says.
            !item.isOpen -> found(item, to)
            else -> {
                item.goal = to
                move(item, ++numbers)
                engine.send(Command.Seek(numbers, to))
            }
        }
        if (isSeen) this.item?.seek = wish.move
        jumped(isSeen)
    }

    /** Playback goes elsewhere now. */
    private fun jumped(isSeen: Boolean = true) {
        jumps++
        hasFollowed = !isSeen
    }

    fun step(isForward: Boolean): Unit =
        command(if (isForward) "stepForward" else "stepBack") {
            wantToPause()
            // A step starts from a picture, and behind the last one there is no other.
            val item = item?.takeIf { it.report.isReady && it.error == null }
            if (item != null && !(isForward && isOver(item))) {
                item.goal = position()
                moved = now()
                move(item, ++numbers)
                item.seek = numbers
                jumped()
                engine.send(Command.Step(numbers, isForward))
            }
        }

    // The queue

    fun next(): Unit =
        command("next") {
            failures = 0
            order.next?.let { goTo(it) }
        }

    fun previous(): Unit =
        command("previous") {
            failures = 0
            val item = item
            val before = order.previous
            if (item != null) {
                val isAtStart = position() - item.range.start < NEAR_START
                if (isAtStart && before != null) goTo(before) else seek(item.range.start)
            }
        }

    fun skipTo(index: Int): Unit =
        command("skipTo") {
            failures = 0
            if (order.size > 0) goTo(index.coerceIn(0, order.size - 1))
        }

    /** Goes to a place in the queue. If that is the open item, it starts over, for which nothing has to open. */
    private fun goTo(index: Int, isSeen: Boolean = true, playing: Int? = null) {
        val item = item
        if (index == order.index && item != null) {
            seek(item.range.start, isSeen)
        } else {
            order = order.at(index)
            go(playing = playing)
            if (!isSeen) this.item?.follow(item)
            hasFollowed = !isSeen
        }
    }

    fun updateQueue(change: (PlaybackQueue) -> List<Media>): Unit =
        update("updateQueue", { order }, { change(it.queue) }) { _, items -> edit(items) }

    private fun edit(items: List<Media>) {
        if (items.isEmpty()) return empty()
        val isFirst = item == null
        val edited = order.edited(items)
        order = edited.order
        when {
            isFirst -> go()
            edited.isAtEnd -> goToEnd()
            edited.isCurrentGone -> go()
            else -> {
                goOn(isAsked = false)
                leaveEnd()
            }
        }
    }

    /**
     * The viewer waits at the end of the queue, and now something stands behind it. It makes no difference whether that
     * came a moment before the end or a moment after it.
     */
    private fun leaveEnd() {
        if (item?.let(::hasEnded) == true && wish.plays && order.index + 1 < order.size) goTo(order.index + 1)
    }

    /** What was open is gone from the queue, and nothing follows. So the viewer stands behind the last item. */
    private fun goToEnd() {
        leave()
        val item = OpenItem(checkNotNull(order.current), now())
        item.viewing.end(PlaybackStatistics())
        item.report = Report(PlaybackStatus.Ended, wish.move)
        this.item = item
        engine.send(Command.Close)
        paint(item)
        name(item)
    }

    fun setRepeat(repeat: Repeat): Unit = command("setRepeat") { order = order.repeating(repeat) }

    fun setShuffled(isShuffled: Boolean): Unit =
        command("setShuffled") { order = order.shuffled(isShuffled, random) }

    // How to play

    fun setSpeed(speed: Float) {
        val new = speed.checked("speed").coerceIn(MIN_SPEED, MAX_SPEED)
        command("setSpeed") {
            this.speed = new
            engine.send(Command.SetRate(rate()))
        }
    }

    /** Plays by this [factor] faster than the app wants. That is too little to notice, so the state does not say it. */
    fun hurry(factor: Float): Unit = change {
        if (factor != haste) {
            haste = factor
            engine.send(Command.SetRate(rate()))
        }
    }

    private fun rate(): Double = speed.toDouble() * haste

    fun setVolume(volume: Float) {
        val new = volume.part("volume")
        command("setVolume") {
            this.volume = new
            engine.send(loudness())
        }
    }

    fun setMuted(isMuted: Boolean): Unit =
        command("setMuted") {
            this.isMuted = isMuted
            engine.send(loudness())
        }

    private fun loudness() = Command.SetVolume(if (isMuted) 0.0 else volume.toDouble())

    fun setRepeatedRange(range: ClosedRange<Duration>?): Unit =
        command("setRepeatedRange") { item?.let { repeat(it, range) } }

    private fun repeat(item: OpenItem, range: ClosedRange<Duration>?) {
        item.choices.repeatedRange = range?.let(item::repeatable)
        if (item.isOpen) engine.send(Command.SetRepeatedRange(item.choices.repeatedRange))
    }

    fun setAudioDelay(delay: Duration): Unit =
        command("setAudioDelay") {
            audioDelay = delay.coerceIn(-MAX_AUDIO_DELAY, MAX_AUDIO_DELAY)
            engine.send(Command.SetAudioDelay(audioDelay))
        }

    fun updateAudioEffects(change: (AudioEffects) -> AudioEffects): Unit =
        update("updateAudioEffects", { audioEffects }, change) { _, new ->
            audioEffects = new
            engine.send(Command.SetEffects(new))
        }

    fun setSubtitleDelay(delay: Duration): Unit =
        command("setSubtitleDelay") {
            item?.let {
                it.choices.subtitleDelay = delay.coerceIn(-MAX_SUBTITLE_DELAY, MAX_SUBTITLE_DELAY)
                if (it.isOpen) engine.send(it.choices.showSubtitles())
            }
        }

    fun setAudioDevice(device: AudioDeviceInfo?): Unit =
        command("setAudioDevice") {
            audioDevice = device
            engine.setAudioDevice(device)
        }

    fun setPlaysInBackground(isAllowed: Boolean): Unit =
        command("setPlaysInBackground") { engine.setPlaysInBackground(isAllowed) }

    fun updatePreferences(change: (PlaybackPreferences) -> PlaybackPreferences): Unit =
        update("updatePreferences", { preferences }, change, ::choose)

    /** What the preferences say now ends what the viewer has chosen before. */
    private fun choose(before: PlaybackPreferences, new: PlaybackPreferences) {
        prefer(new)
        val choices = item?.choices ?: return
        val hasOtherSound =
            new.audioLanguages != before.audioLanguages || new.prefersAudioDescription != before.prefersAudioDescription
        if (hasOtherSound) {
            choices.audio = null
            // Without this, what plays would go on until the next item.
            if (item?.isOpen == true) engine.send(Command.Select(Lane.Sound, null))
        }
        if (new.subtitles != before.subtitles) {
            choices.awaited = null
            choices.hidesSubtitles = false
            if (choices.subtitles != null) {
                choices.subtitles = null
                engine.send(choices.showSubtitles())
            }
        }
    }

    private fun prefer(new: PlaybackPreferences) {
        if (new == preferences) return
        preferences = new
        engine.prefer(new, view)
    }

    // Tracks. The offer is empty until the engine has opened the item.

    fun selectVideo(track: Track.Video?): Unit =
        command("selectVideo") {
            val choices = item?.takeIf { it.isOpen }?.choices
            val place = track?.let { choices?.offered?.place(it) }
            if (choices != null && (track == null || place != null)) {
                choices.video = track?.let(choices.offered::same)
                engine.send(Command.Select(Lane.Picture, place))
            }
        }

    fun selectAudio(track: Track.Audio): Unit =
        command("selectAudio") {
            val choices = item?.choices
            val place = choices?.offered?.place(track)
            if (place != null) {
                prefer(preferences.liking(track))
                choices.audio = choices.offered.same(track)
                engine.send(Command.Select(Lane.Sound, place))
            }
        }

    fun selectSubtitles(track: Track.Subtitles?): Unit =
        command("selectSubtitles") {
            val choices = item?.choices
            if (track == null || choices?.offered?.place(track) != null) {
                choices?.awaited = null
                read(track, choices)
                if (item?.isOpen == true && choices != null) engine.send(choices.showSubtitles())
            }
        }

    /** The viewer wants to read [track], also in the next items. Null for as little as possible. */
    private fun read(track: Track.Subtitles?, choices: Choices?) {
        prefer(preferences.liking(track))
        choices?.subtitles = track?.let(choices.offered::same)
        choices?.hidesSubtitles = track == null
        if (track == null || track.id == choices?.second?.id) choices?.second = null
    }

    fun addSubtitles(file: SubtitleFile, isChosen: Boolean): Unit =
        command("addSubtitles") {
            val item = item
            if (item != null) {
                if (file !in item.media.subtitles) {
                    order = order.adding(file)
                    item.media = checkNotNull(order.current).media
                    if (item.isOpen) engine.send(Command.AddSubtitles(file.script()))
                }
                if (isChosen) {
                    item.choices.awaited = item.media.subtitles.indexOf(file)
                    if (readAwaited(item.choices)) engine.send(item.choices.showSubtitles())
                }
            }
        }

    /** Chooses the file that the viewer has added, once the engine has it. Returns whether it has. */
    private fun readAwaited(choices: Choices): Boolean {
        val track = choices.awaited?.let(choices.offered::file) ?: return false
        choices.awaited = null
        read(track, choices)
        return true
    }

    fun availableSecondSubtitles(): List<Track.Subtitles> =
        synchronized(lock) {
            val choices = item?.choices ?: return emptyList()
            val current = choices.currentSubtitles
            choices.offered.subtitles.filter { !it.isForced && it.id != current?.id && choices.offered.canBeSecond(it) }
        }

    fun selectSecondSubtitles(track: Track.Subtitles?): Unit =
        command("selectSecondSubtitles") {
            val choices = item?.takeIf { it.isOpen }?.choices ?: return@command
            if (track == null || (track.id != choices.currentSubtitles?.id && choices.offered.canBeSecond(track))) {
                choices.second = track?.let(choices.offered::same)
                engine.send(choices.showSubtitles())
            }
        }

    fun skipAd(): Unit =
        command("skipAd") {
            if (item?.ad?.canSkip == true) {
                isSkippingAd = true
                engine.send(Command.SkipAd)
            }
        }

    // Pictures

    /** The pictures are at [output] now. Whoever calls this calls [publish] as well, once they have no lock any more. */
    fun showAt(output: VideoOutput?, size: ViewSize?) {
        synchronized(lock) {
            if (isClosed) return
            // The last picture of the item before is not on another surface.
            if (output !== this.output) item?.lastSize = null
            this.output = output
            // Without a place the last size still counts, because the viewer is back in a moment.
            if (size != null && size != view) {
                view = size
                engine.prefer(preferences, size)
            }
            look()
        }
    }

    suspend fun awaitReady(): Boolean {
        val state =
            state.first {
                // Behind the end of a queue there can be nothing that ever opens.
                val isOver = it.status == PlaybackStatus.Ended && !place.isOpen
                it.status == PlaybackStatus.Idle || it.error != null || isOver || it.isReady && !it.isSeeking
            }
        return state.isReady && state.error == null
    }

    suspend fun snapshot(): Bitmap? = state.value.videoSize?.let { outputs.snapshot(it) }

    suspend fun thumbnail(position: Duration): Bitmap? {
        val question =
            synchronized(lock) {
                val item = item?.takeIf { it.error == null } ?: return null
                thumbnails.ask(item.number ?: return null, item.nearest(position))
            }
        return try {
            question.answer.await()?.let { engine.bitmap(it) }
        } finally {
            synchronized(lock) { thumbnails.rest(question) }
        }
    }

    // What the engine says

    override fun onNews(news: News) {
        if (news is News.Preview) return thumbnails.hear(news)
        change { itemOf(news.item)?.let { hear(it, news) } }
    }

    private fun itemOf(number: Int): OpenItem? = item?.takeIf { it.number == number } ?: next?.takeIf { it.number == number }

    private fun hear(item: OpenItem, news: News) {
        val ad = item.ad
        val hadTimeline = item.timeline != null
        val song = item.song
        item.hear(news, interpreter)
        when (news) {
            is News.Status -> hear(item, news)
            is News.Ready -> hear(item, news)
            is News.Begun -> hear(item, news)
            is News.Followed -> hear(item, news)
            // If the item was open before, there are choices, and now they have a place.
            is News.Offer -> {
                val _ = readAwaited(item.choices)
                item.choices.commands().forEach(engine::send)
            }
            is News.Cover -> if (item.artwork == null && item.painter == null) paint(item)
            is News.Ad -> tellOfAds(item, ad)
            is News.Range -> tell(item, news.toEvent(item.media))
            is News.Message -> tell(item, news.toEvent(item.media))
            // The part was set before, and behind the end the engine would look for its start again and again.
            is News.Timeline -> if (!hadTimeline) item.choices.repeatedRange?.let { repeat(item, it) }
            is News.About -> if (item.song != song) tellOfSong(item)
            else -> Unit
        }
    }

    private fun hear(item: OpenItem, news: News.Status) {
        val phase = news.phase
        // Who has seen it to its end does not care any more. If they go back, the error is there to open it anew.
        if (phase == News.Status.Phase.Failed && hasEnded(item)) return
        item.report = item.report.after(news) { errorOf(item) }
        if (item !== this.item) return
        // Nothing that is only prepared says these.
        if (phase == News.Status.Phase.Playing || phase == News.Status.Phase.Buffering) item.isThere = true
        val isCurrent = news.number >= wish.move
        if (isCurrent && item.viewing.isOver && !isOver(item)) item.viewing = Viewing(moved, engine.statistics())
        item.viewing.hear(news)
        // Otherwise the viewer has gone somewhere else since then.
        if (isCurrent && phase == News.Status.Phase.Ended) ended(item)
        if (isCurrent && phase == News.Status.Phase.Failed) failed(item)
    }

    private fun errorOf(item: OpenItem): XvpException =
        item.error ?: XvpException.Internal("The engine does not say why it has failed").also { item.error = it }

    private fun hear(item: OpenItem, news: News.Ready) {
        item.isThere = true
        item.arrived = maxOf(item.arrived, news.number)
        item.report = item.report.copy(isReady = true)
        failures = 0
        if (news.number >= wish.move && news.number == item.seek) save(item)
    }

    private fun hear(item: OpenItem, news: News.Begun) {
        // Whoever goes straight to the end has seen the end before the picture there.
        val isFirst = item.viewing.startDelay == null && !item.viewing.isOver
        if (isFirst) tell(PlayerEvent.Started(item.media, item.viewing.start(now() - news.ago)))
    }

    /** The item is over, and the next one plays already. But the viewer can have wanted something else since then. */
    private fun hear(item: OpenItem, news: News.Followed) {
        if (item !== this.item) return
        val to = if (news.number < wish.move) item.goal else item.choices.repeatedRange?.start
        if (to != null) return reopen(to)
        item.report = Report(PlaybackStatus.Ended, wish.move, isReady = true)
        seen(item)
        when (val following = order.following) {
            null -> goToEnd()
            // The engine has nothing of the item any more, so it cannot go back in it.
            order.index -> {
                reopen(item.range.start)
                jumped(isSeen = false)
            }
            else -> goTo(following, isSeen = false, playing = news.next)
        }
    }

    private fun ended(item: OpenItem) {
        seen(item)
        val following = order.following
        if (wish.plays && following != null) goTo(following, isSeen = false)
    }

    /** The viewer has seen it to its end. */
    private fun seen(item: OpenItem) {
        finish(item, FinishReason.Ended)
        item.key.hasEnded = true
        resume?.save(item.media.id, null, item.duration)
    }

    private fun failed(item: OpenItem) {
        val error = errorOf(item)
        save(item)
        finish(item, FinishReason.Failed, error)
        // From here on the engine has no answer any more.
        if (item.isThere && item.report.isReady) item.goal = position()
        item.isThere = false
        item.silence()
        thumbnails.forget()
        failures++
        val next = order.next
        val isLost = error is XvpException.Network
        val skips = preferences.skipsFailedItems && wish.plays && !isLost && order.queue.repeat != Repeat.One
        // Once all of them have failed, it would go round for ever.
        if (skips && next != null && failures < order.size) {
            order = order.at(next)
            go()
            hasFollowed = true
        }
    }

    override fun onFailed(item: Int, number: Int, error: XvpException): Unit = change {
        itemOf(item)?.error = error
        note(error)
    }

    override fun onRecovered(item: Int, error: XvpException): Unit = change {
        itemOf(item)?.let { tell(it, PlayerEvent.Recovered(it.media, error)) }
        note(error)
    }

    override fun onUseless(news: News.Useless, error: XvpException): Unit = change {
        val item = itemOf(news.item)
        val file = item?.media?.subtitles?.getOrNull(news.script)
        if (file != null) {
            item.choices.hear(news)
            tell(item, PlayerEvent.SubtitlesFailed(item.media, file, error))
        }
        note(error)
    }

    /** If it is about an item that comes next, the app hears of it when that opens. */
    private fun tell(item: OpenItem, event: PlayerEvent) {
        if (item === this.item) tell(event) else item.events += event
    }

    override fun onHeld(reason: PauseReason?): Unit = change { hold = reason }

    override fun onStopped(wish: Int, reason: PauseReason): Unit = change {
        // Otherwise the viewer has pressed "play" after that.
        if (wish == wishes) {
            isToldToPlay = false
            this.wish = this.wish.copy(plays = false, reason = reason)
        }
    }

    override fun onAudioDeviceLost(): Unit = change { audioDevice = null }

    // What an app hears

    /** Calls the app later, without the lock, and when it can see all that has led to this. */
    private fun tell(event: PlayerEvent) {
        scope.launch(events) {
            // This thread can be faster than the one that is still at work on the change.
            synchronized(lock) {}
            publish()
            try {
                onEvent(event)
            } catch (error: Exception) {
                // Statistics are no reason to end a film. But an error, such as that of a test, goes on.
                logError("onEvent has failed", error)
            }
        }
    }

    private fun tellOfAds(item: OpenItem, before: Ad?) {
        val ad = item.ad
        if (item !== this.item || ad?.id == before?.id && ad?.index == before?.index) return
        if (before != null) tell(PlayerEvent.AdFinished(item.media, before, isSkippingAd))
        if (ad != null) tell(PlayerEvent.AdStarted(item.media, ad))
        isSkippingAd = false
    }

    private fun tellOfSong(item: OpenItem) {
        val song = item.song ?: return
        // What is only prepared begins with it.
        val position = if (item === this.item) position() else Duration.ZERO
        val values = mapOf(OpenItem.SONG to song)
        tell(item, PlayerEvent.TimedMetadata(item.media, scheme = "icy", start = position, values = values))
    }

    private fun finish(item: OpenItem, reason: FinishReason, error: XvpException? = null) {
        if (item.viewing.isOver) return
        item.ad?.let { tell(PlayerEvent.AdFinished(item.media, it)) }
        isSkippingAd = false
        val statistics = statistics(item)
        item.viewing.end(statistics)
        tell(PlayerEvent.Finished(item.media, reason, error, statistics))
    }

    /** Remembers where the viewer is. */
    private fun save(item: OpenItem) {
        if (!item.report.isReady || hasEnded(item) || item.liveEdge != null) return
        // After a mistake the engine does not know the place any more. The store has one that is a few seconds old.
        if (!engine.hasOpened(item.number)) return
        resume?.save(item.media.id, placeToKeep(position(), item.range, item.isSound), item.duration)
    }

    // What an app reads

    fun position(): Duration = place.position(engine)

    fun progress(): Progress {
        while (true) progressAt(place)?.let { return it }
    }

    /** Null if something has changed meanwhile. The numbers could belong to two items, or to two sides of a seek. */
    private fun progressAt(place: Place): Progress? {
        val loaded = place.loaded(engine)
        val position = place.position(engine)
        if (place !== this.place) return null
        return Progress(
            media = place.media,
            position = position,
            range = place.range,
            buffered = loaded.parts,
            liveEdge = place.liveEdge,
            startDate = place.startDate,
            adPosition = loaded.adPosition,
        )
    }

    /** All of one moment. Perhaps nobody has seen it yet, but then [change] speaks in a moment. */
    fun moment(): PlayerMoment {
        while (true) {
            // Without the lock, because the engine can wait for somebody who wants to tell us something.
            val place = place
            val progress = progressAt(place) ?: continue
            synchronized(lock) {
                if (place === this.place) {
                    return PlayerMoment(
                        state = screen.drawn,
                        progress = progress,
                        cues = screen.drawnCues,
                        wantsToPlay = wish.plays,
                        presses = presses,
                        jump = jumps,
                        hasFollowed = hasFollowed,
                        isClosed = isClosed,
                        number = screen.drawnNumber,
                        order = order,
                    )
                }
            }
        }
    }

    fun progress(every: Duration): Flow<Progress> = progressOf(screen.motion, every, ::progress)

    fun statistics(): PlaybackStatistics =
        synchronized(lock) { item?.let(::statistics) } ?: PlaybackStatistics()

    fun statistics(every: Duration): Flow<PlaybackStatistics> = statisticsOf(screen.motion, every, ::statistics)

    private fun statistics(item: OpenItem): PlaybackStatistics {
        val isOpen = item.isThere && engine.hasOpened(item.number)
        return item.viewing.statistics(if (isOpen) engine.statistics() else PlaybackStatistics(), item)
    }

    /** Keeps an [error] for [report]. Its text has no address, header or token. */
    private fun note(error: XvpException) {
        if (errors.size == MOST_ERRORS) errors.removeFirst()
        errors += "${clock.now()} $error"
    }

    fun report(): String {
        val state = state.value
        val errors = synchronized(lock) { errors.toList() }
        return buildString {
            appendLine(engine.describe())
            appendLine("${state.status}, live: ${state.isLive}, video: ${state.videoSize}, speed: ${state.speed}")
            appendLine(state.preferences)
            appendLine(statistics())
            errors.forEach(::appendLine)
        }
    }

    // What there is to see

    private fun now(): ComparableTimeMark = engine.timeSource.markNow()

    private fun status(): PlaybackStatus {
        val report = item?.report ?: Report()
        // While it pauses, the end of an item is only the border to the next one.
        val isBorder = report.status == PlaybackStatus.Ended && !wish.plays && order.following != null
        val isQuiet = isBorder || hasJustMoved() && moved.elapsedNow() < PATIENCE
        return fold(wish, hold, if (isQuiet) Report(PlaybackStatus.Playing, report.move, isReady = true) else report)
    }

    /**
     * Whether media is missing only because of a seek, or because one item follows another. For a moment that is no
     * reason to show a spinner, unless there is one already.
     */
    private fun hasJustMoved(): Boolean {
        val item = item ?: return false
        if (screen.drawn.isWaiting || wish.move <= item.arrived) return false
        return when (item.report.status) {
            PlaybackStatus.Buffering -> true
            PlaybackStatus.Loading -> item.isSequel && !item.report.isReady
            // The engine is done with it, and the picture comes a moment later.
            PlaybackStatus.Playing -> !item.report.isReady
            else -> false
        }
    }

    /** Whether the last picture of the item before stays, so that there is no black between two films. */
    private fun keepsPicture(item: OpenItem): Boolean =
        item.lastSize != null && !item.report.isReady && item.error == null && moved.elapsedNow() < PATIENCE

    /** Does what follows from a change, and makes what is to be seen of it. Nobody sees that before [publish]. */
    private fun look() {
        prepare()
        tellWish()
        val item = item
        val status = status()
        val hasStopped = status is PlaybackStatus.Paused || status is PlaybackStatus.Interrupted
        if (item != null && hasStopped && screen.drawn.canPause) save(item)
        remind(item, status)
        bePatient()
        place =
            if (item == null) Place()
            else
                Place(
                    media = item.media,
                    opening = item.number,
                    number = wish.move,
                    goal = item.goal?.let(item::nearest)?.takeIf { it.isFinite() } ?: item.range.start,
                    isThere = item.isThere,
                    range = item.range,
                    isRangeKnown = item.timeline != null,
                    liveEdge = item.liveEdge,
                    startDate = item.startDate,
                )
        val state = stateOf(item, status)
        val clock = if (state.ad == null) speed else 1f // an ad has a speed of its own
        screen.draw(
            item = item,
            state = state,
            cues = item?.cues.orEmpty(),
            motion = Motion(item, wish.move, item?.timeline, state.ad, speed = if (state.isPlaying) clock else 0f),
            // Rust tells the size once a picture is on the display. Often that is long before there is enough to play.
            output = output.takeIf { state.videoSize != null },
            wish = wish.plays,
        )
    }

    private fun stateOf(item: OpenItem?, status: PlaybackStatus): PlayerState =
        PlayerState(
            status = status,
            queue = order.queue,
            metadata = item?.metadata() ?: Metadata(),
            duration = item?.duration,
            isLive = item?.timeline?.isLive == true,
            isReady = item?.report?.isReady == true,
            isSeeking = item != null && item.seek == wish.move && item.seek > item.arrived && !isOver(item),
            videoSize = item?.run { videoSize ?: lastSize?.takeIf { keepsPicture(this) } },
            tracks = item?.choices?.tracks() ?: Tracks(),
            chapters = item?.chapters.orEmpty(),
            ad = item?.ad,
            speed = speed,
            volume = volume,
            isMuted = isMuted,
            repeatedRange = item?.choices?.repeatedRange,
            audioDelay = audioDelay,
            audioDevice = audioDevice,
            subtitleDelay = item?.choices?.subtitleDelay ?: Duration.ZERO,
            preferences = preferences,
            audioEffects = audioEffects,
        )

    /** Shows the last change. Never under the lock, because an app can hear of it at once. */
    fun publish() {
        screen.show()
        if (isAbandoned) closeIfStill()
    }

    /** While it plays, the store hears now and then where the viewer is. */
    private fun remind(item: OpenItem?, status: PlaybackStatus) {
        val isWanted = resume != null && status == PlaybackStatus.Playing && item?.liveEdge == null
        if (!isWanted) {
            reminder?.cancel()
            reminder = null
        } else if (reminder == null) {
            reminder =
                waiting.launch {
                    while (true) {
                        delay(REMINDER)
                        change { this@PlayerCore.item?.let(::save) }
                    }
                }
        }
    }

    /** Looks again when the viewer begins to wonder. */
    private fun bePatient() {
        val end = moved + PATIENCE
        val isPatient = hasJustMoved() || item?.let(::keepsPicture) == true
        if (patience != null || !isPatient || end.hasPassedNow()) return
        patience =
            waiting.launch {
                // It can take a while until this begins.
                delay(-end.elapsedNow())
                change { patience = null }
            }
    }

    /** Loads the picture of [Media.artwork], or takes that of the file. */
    private fun paint(item: OpenItem) {
        item.painter?.cancel()
        item.painter = null
        val media = item.media
        val cover = item.cover
        if (media.artwork == null && cover == null) {
            item.artwork = null
            return
        }
        item.painter =
            waiting.launch {
                val artwork = media.artwork?.let { engine.artwork(media) } ?: cover?.let { engine.bitmap(it) }
                change {
                    if (item.media.artwork == media.artwork) {
                        item.artwork = artwork
                        item.painter = null
                        // The file was slower than the server that has no picture.
                        if (artwork == null && item.cover !== cover) paint(item)
                    }
                }
            }
    }

    /** Asks what the file is called, which can take a while, because another app may have to answer. */
    private fun name(item: OpenItem) {
        val media = item.media
        if (media.title != null || item.key.name != null || item.namer?.isActive == true) return
        item.namer =
            waiting.launch {
                val name = engine.name(media) ?: return@launch
                change { if (item.media.uri == media.uri) item.key.name = name }
            }
    }

    // The end

    fun close() {
        synchronized(lock) {
            if (isClosed) return
            leave()
            next?.let(::forget)
            next = null
            item = null
            thumbnails.close()
            output = null
            isClosed = true
            place = Place()
            screen.draw(item = null, PlayerState(), emptyList(), Motion(isOver = true), output = null)
            waiting.cancel()
            // The last event and the last place are on their way, and nothing comes after them.
            val _ = job.complete()
            engine.close()
        }
        publish()
    }

    suspend fun awaitClosed() {
        job.join()
        engine.awaitClosed()
    }

    /** Nobody can reach the player any more. What can be heard goes on, and the rest ends here. */
    fun abandon() {
        isAbandoned = true
        closeIfStill()
    }

    private fun closeIfStill() {
        val isStill =
            synchronized(lock) {
                val state = screen.drawn
                val goesOn = state.canPause || state.status == PlaybackStatus.Interrupted(PauseReason.OtherApp)
                !isClosed && !goesOn
            }
        if (isStill) {
            logWarning("Nobody has closed a player. Use retainXvpPlayer or ViewModel(player), or call close()")
            close()
        }
    }

    private companion object {
        const val MIN_SPEED = 0.25f
        const val MAX_SPEED = 4f
        const val MOST_ERRORS = 10

        /** Up to here [previous] goes to the item before. */
        val NEAR_START = 3.seconds
        val MAX_AUDIO_DELAY = 500.milliseconds
        val MAX_SUBTITLE_DELAY = 1.minutes
        val REMINDER = 10.seconds

        /** As long as this nobody feels that a seek or the next item takes time. */
        val PATIENCE = 300.milliseconds
    }
}
