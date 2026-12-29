package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.media.AudioDeviceInfo
import android.view.Surface
import kotlin.time.Clock
import kotlin.time.ComparableTimeMark
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What an item is for a [SimulatedEngine]. */
@InternalXvpApi
public class SimulatedItem(
    /** Null for a live stream. */
    internal val duration: Duration? = 10.minutes,
    /** How long it takes until the first picture, and after a seek to a place that is not loaded. */
    internal val loadsIn: Duration = 100.milliseconds,
    internal val tracks: Tracks = Tracks(),
    internal val metadata: Metadata = Metadata(),
    internal val chapters: List<Chapter> = emptyList(),
    internal val videoSize: VideoSize? = VideoSize(1920, 1080),
    /** Fails with this instead of getting ready. */
    internal val error: XvpException? = null,
)

/**
 * Plays nothing, but says what Rust would say, in the same order. It has the clock of a test, so two hours pass in no
 * time.
 *
 * Whoever holds [lock] changes the model and puts the news into the [outbox]. They are told without the lock. What the
 * player says is done a moment later, as in Rust, but what the test does is done before the call returns.
 *
 * @param scope everything stops with it
 * @param elapsed how long the test runs already. So all engines of a test know the same time of day
 * @param catalog what each item is. It is asked when the item opens
 */
@InternalXvpApi
public class SimulatedEngine(
    private val scope: CoroutineScope,
    override val dispatcher: CoroutineDispatcher,
    override val timeSource: TimeSource.WithComparableMarks,
    elapsed: Duration = Duration.ZERO,
    private val catalog: (Media) -> SimulatedItem = { SimulatedItem() },
) : PlayerEngine() {

    private val lock = Any()
    private val inbox = ArrayDeque<() -> Unit>()
    private val outbox = ArrayDeque<(Listener) -> Unit>()
    private var isTelling = false
    private lateinit var listener: Listener

    /** Wakes it when something happens by itself. */
    private var alarm: Job? = null

    private var show: Show? = null
    private var ready: Show? = null

    /** The item that has ended. The player does not know yet that the next one plays. */
    private var before: Show? = null

    private var network = Network.Good
    private var preferences = PlaybackPreferences()
    private var rate = 1.0
    private var isWanted = false
    private var wish = 0
    private var hold: PauseReason? = null
    private var isClosed = false

    /** Where the open item is, for everybody. */
    @Volatile private var moment: Moment? = null

    private enum class Network {
        Good,

        /** Nothing arrives. */
        Stalled,

        /** The device has no connection. */
        Gone,
    }

    private val began = timeSource.markNow() - elapsed

    override val clock: Clock =
        object : Clock {
            override fun now(): Instant = START + began.elapsedNow()
        }

    /** Shows an app the very tracks and subtitles that the test has given. */
    internal val interpreter: Interpreter = Memory()

    /** Makes the player for this engine. */
    public fun newPlayer(onEvent: (PlayerEvent) -> Unit = {}): XvpPlayer =
        XvpPlayer(PlayerCore(this, onEvent = onEvent, interpreter = interpreter))

    // What the test does

    /** No more media arrives until [recover]. */
    public fun stall(): Unit = now { network = Network.Stalled }

    /** There is no network until [recover]. */
    public fun disconnect(): Unit = now { network = Network.Gone }

    /** Ends [stall] and [disconnect]. What has failed in the meantime stays so. */
    public fun recover(): Unit = now { network = Network.Good }

    /** The open item fails. */
    public fun fail(error: XvpException): Unit = now { show?.let { fail(it, error) } }

    /** Something holds playback until [endInterruption]. */
    public fun interrupt(reason: PauseReason): Unit = now {
        hold = reason
        outbox += { it.onHeld(reason) }
    }

    /** Ends [interrupt]. The item goes on if somebody still wants it to play. */
    public fun endInterruption(): Unit = now {
        hold = null
        outbox += { it.onHeld(null) }
    }

    /** Pauses for [PauseReason.Disconnected]. Does nothing while nobody wants to play. */
    public fun unplugHeadphones(): Unit = now { stopFor(PauseReason.Disconnected) }

    /** Another app plays for good, or Android does not let this one play. */
    public fun loseFocus(reason: PauseReason): Unit = now { stopFor(reason) }

    private fun stopFor(reason: PauseReason) {
        if (!isWanted) return
        isWanted = false
        val ended = wish
        outbox += { it.onStopped(ended, reason) }
    }

    /** Shows [ad] from its start, while the open item stands still. Null ends it. */
    public fun showAd(ad: Ad?): Unit = now {
        show?.let { show ->
            show.ad = ad
            show.adPosition = Duration.ZERO
            val spot = ad?.run { News.Ad.Spot(id, index, count, duration, canSkip, offersSkip = canSkip) }
            say(News.Ad(show.item, spot))
        }
    }

    /** Shows [cues] over the open item at once, whatever times they have. An empty list takes them away. */
    public fun showCues(cues: List<Cue>): Unit = now {
        show?.let { show ->
            show.cues = cues
            say(News.Cues(show.item, cues.map { EngineCue(it.start, it.end, it.text, emptyList(), null, it.isSecond) }))
        }
    }

    /** Something goes wrong, and the item plays on. */
    internal fun recoverFrom(error: XvpException) = now {
        show?.let { show -> outbox += { it.onRecovered(show.item, error) } }
    }

    /** Nobody can read the [file], one of [Media.subtitles] of the open item. */
    public fun failSubtitles(file: SubtitleFile, error: XvpException): Unit = now { show?.fail(file.script(), error) }

    // What the player says

    override fun start(listener: Listener) {
        this.listener = listener
    }

    override fun open(media: Media, opening: Opening): Unit = soon {
        // If the item before has ended while the command was on its way, this one plays already.
        val show = listOfNotNull(ready, this.show).find { it.item == opening.item } ?: Show(media, opening)
        if (show === ready) ready = null
        rate = opening.rate
        // Whether to play is the matter of setPlaying alone. What the device has just stopped stays so in the next item.
        show.load()
        this.show = show
        before = null
    }

    override fun prepare(media: Media, opening: Opening): Unit = soon { ready = Show(media, opening) }

    override fun update(media: Media): Unit = Unit

    override fun send(command: Command): Unit = soon {
        // Until the player knows of the next item, it speaks of the one before.
        val show = show.takeIf { before == null }
        when (command) {
            is Command.Prepare -> ready = null
            is Command.Follow -> {
                before = null
                this.show?.follow(command.number)
            }
            Command.Close -> {
                this.show = null
                ready = null
                before = null
            }
            is Command.SetRate -> rate = command.rate
            is Command.Seek -> show?.go(command.number, command.to)
            is Command.Step -> show?.go(command.number, show.position + if (command.isForward) PICTURE else -PICTURE)
            is Command.SetRepeatedRange -> show?.repeated = command.range
            is Command.Select -> show?.select(command.lane, command.choice)
            is Command.ShowSubtitles -> show?.showSubtitles(command.choice)
            is Command.AddSubtitles -> show?.add(command.script)
            Command.SkipAd -> show?.leaveAd()
            is Command.Preview ->
                if (show != null && command.position != null) say(News.Preview(show.item, command.number, null))
            else -> Unit
        }
    }

    override fun setPlaying(wish: Int, isPlaying: Boolean): Unit = soon {
        this.wish = wish
        isWanted = isPlaying
    }

    override fun prefer(preferences: PlaybackPreferences, view: ViewSize?): Unit = soon {
        this.preferences = preferences
        show?.let { if (it.isAutomatic) it.showSubtitles(SubtitleChoice.Automatic) }
    }

    override fun position(number: Int): Long =
        moment?.takeIf { it.number >= number }?.position()?.inWholeNanoseconds ?: Native.UNKNOWN

    override fun loaded(): Loaded = moment?.loaded() ?: Loaded()

    override fun statistics(): PlaybackStatistics =
        synchronized(lock) {
            val show = before ?: show ?: return PlaybackStatistics()
            PlaybackStatistics(
                played = show.played(),
                stallCount = show.stallCount,
                stallTime = show.stallTime,
                bufferedAhead = moment?.run { loadedUntil() - position() } ?: Duration.ZERO,
            )
        }

    override fun show(surface: Surface?): Unit = Unit

    override fun setAudioDevice(device: AudioDeviceInfo?): Unit = Unit

    override fun setPlaysInBackground(allowed: Boolean): Unit = Unit

    override suspend fun name(media: Media): String? = null

    override suspend fun artwork(media: Media): Bitmap? = null

    override suspend fun bitmap(cover: News.Cover): Bitmap? =
        synchronized(lock) { listOfNotNull(show, ready).find { it.item == cover.item }?.what?.metadata?.artwork }

    override suspend fun bitmap(picture: News.Preview.Picture): Bitmap? = null

    override fun describe(): String = "Simulation"

    override fun close() {
        synchronized(lock) {
            isClosed = true
            alarm?.cancel()
            inbox.clear()
            outbox.clear()
            show = null
            ready = null
            before = null
            moment = null
        }
    }

    override suspend fun awaitClosed(): Unit = Unit

    // How it works

    /** The player has a lock when it says something, so nobody answers in here. */
    private fun soon(action: () -> Unit) {
        synchronized(lock) { if (!isClosed) inbox += action }
        scope.launch(dispatcher) { work() }
    }

    private fun now(action: () -> Unit) {
        synchronized(lock) { if (!isClosed) inbox += action }
        work()
    }

    private fun say(news: News) {
        outbox += { it.onNews(news) }
    }

    private fun work() {
        synchronized(lock) {
            if (isClosed) return
            catchUp()
            while (true) {
                val action = inbox.removeFirstOrNull() ?: break
                action()
                catchUp()
            }
            setAlarm()
            // Whoever is telling already goes on with these. So they keep their order.
            if (isTelling) return
            isTelling = true
        }
        while (true) {
            val news =
                synchronized(lock) {
                    val news = outbox.removeFirstOrNull()
                    if (news == null) isTelling = false
                    news
                } ?: return
            news(listener)
        }
    }

    /** Does what the time has brought, and says what is new. */
    private fun catchUp() {
        val show = show
        show?.move()
        val ready = ready
        if (ready != null && show != null && show.isLoaded && show.left <= show.headStart) ready.load()
        ready?.move()
        ready?.speak()
        if (ready != null && show != null && before == null && ready.follows(show)) {
            say(News.Followed(show.item, show.number, ready.item))
            before = show
            this.show = ready
            this.ready = null
        }
        this.show?.speak()
        moment = (before ?: this.show)?.moment()
    }

    private fun setAlarm() {
        alarm?.cancel()
        val rest = listOfNotNull(show?.rest(), ready?.rest()).minOrNull()
        alarm =
            rest?.let {
                scope.launch(dispatcher) {
                    delay(it)
                    work()
                }
            }
    }

    private fun fail(show: Show, error: XvpException) {
        show.error = error
        outbox += { it.onFailed(show.item, show.number, error) }
    }

    /** One opening of an item. */
    private inner class Show(media: Media, opening: Opening) {
        val item = opening.item
        val what = catalog(media)

        /** Files with subtitles. They stand behind those that the item has itself. */
        private val files = opening.scripts.toMutableList()

        /** The last command that moves, and the last one of these that was carried out. After a failure none is. */
        var number = item
            private set

        private var placed = item

        private val born = timeSource.markNow()

        private val isClip = opening.end != null

        /** The end of the media, or of the clip. That of a live stream moves on. */
        private val length: Duration = minOf(what.duration ?: Duration.INFINITE, opening.end ?: Duration.INFINITE)
        private val end: Duration
            get() = if (what.duration == null) LIVE_WINDOW + born.elapsedNow() else length

        var position: Duration = (opening.start ?: if (what.duration == null) end - LIVE_DISTANCE else Duration.ZERO)
            .coerceIn(Duration.ZERO, if (what.duration == null) end - LIVE_DISTANCE else length)
            private set

        /** When it was at [position]. */
        private var mark: ComparableTimeMark = born

        /** How fast the clock has run since. 0 if it stands still. */
        private var speed = 0.0

        private var isLoading = false

        /** How long it still takes until the picture is there that somebody waits for. */
        private var missing = what.loadsIn

        private var loadedFrom = position
        private var loadedUntil = position

        /** Whether the first picture was there. */
        var isLoaded = false
            private set

        var hasEnded = false
            private set

        var error: XvpException? = null

        /** For how long it has played. */
        private var ran = Duration.ZERO

        /** Whether the viewer has seen or heard something of it since it began. */
        private var hasBegun = false

        // What was said last.
        private var phase: Pair<Int, News.Status.Phase>? = null
        private var answered = 0
        private var hasShape = false
        private var timelineAt: ComparableTimeMark? = null
        private var text: Int? = null

        var isAutomatic = true
            private set

        var repeated: ClosedRange<Duration>? = null
        /** The media stands still while there is one. */
        var ad: Ad? = null
        var adPosition = Duration.ZERO
        var cues = emptyList<Cue>()

        var stallCount = 0
            private set

        var stallTime = Duration.ZERO
            private set

        private var isStalled = false

        /** How much is left to play. */
        val left: Duration
            get() = end - position

        /** So long before the end the next item begins to load. It has the same time at a higher speed. */
        val headStart: Duration
            get() = HEAD_START * maxOf(rate, 1.0)

        fun load() {
            if (!isLoaded && !isLoading) {
                isLoading = true
                mark = timeSource.markNow()
            }
        }

        fun go(number: Int, to: Duration) {
            this.number = number
            if (error != null) return
            placed = number
            position = to.coerceIn(Duration.ZERO, if (what.duration == null) end - LIVE_DISTANCE else end)
            if (hasEnded) hasBegun = false
            hasEnded = false
            if (isLoaded && position in loadedFrom..loadedUntil) {
                isLoading = false
                return
            }
            // What loads already takes no longer because of this.
            if (isLoaded) {
                isLoading = true
                missing = what.loadsIn
            }
            loadedFrom = position
            loadedUntil = position
        }

        /** The player knows of it now, and the clock runs on. */
        fun follow(number: Int) {
            this.number = number
            placed = number
        }

        /** Whether it goes on without a gap, because the one [before] it has just come to its end. */
        fun follows(before: Show): Boolean =
            isLoaded && error == null && before.hasEnded && before.isPlaying && !before.isClip

        /** Whether the clock runs, or has run until now. */
        private val isPlaying: Boolean
            get() = speed > 0

        /** Goes on from the last time until now. */
        fun move() {
            val time = timeSource.markNow()
            val passed = time - mark
            mark = time
            if (error != null) return
            if (isStalled) stallTime += passed
            if (isLoading) {
                if (network == Network.Good) missing -= passed
                if (missing <= Duration.ZERO) land()
                else if (network == Network.Gone && !isLoaded) fail(this, XvpException.Network())
            }
            if (isLoading || !isLoaded) return
            if (ad == null) position += passed * speed else adPosition += passed * speed
            if (speed > 0) ran += passed
            val part = repeated
            if (part != null && speed > 0 && position >= minOf(part.endInclusive, end)) position = part.start
            if (network == Network.Good) {
                loadedUntil = minOf(end, maxOf(loadedUntil, position + AHEAD))
                loadedFrom = maxOf(loadedFrom, position - BEHIND)
            }
            position = minOf(position, loadedUntil)
            hasEnded = position >= end && what.duration != null
        }

        fun played(): Duration = ran + if (speed > 0) mark.elapsedNow() else Duration.ZERO

        private fun land() {
            isLoading = false
            isLoaded = true
            if (what.error != null) fail(this, what.error)
        }

        /** Whether there is nothing left to play, although there should be. */
        private val isEmpty: Boolean
            get() = position >= loadedUntil && loadedUntil < end

        private fun phaseNow(): News.Status.Phase =
            when {
                error != null -> News.Status.Phase.Failed
                hasEnded -> News.Status.Phase.Ended
                !isLoaded -> News.Status.Phase.Loading
                network == Network.Gone && (isLoading || isEmpty) -> News.Status.Phase.Reconnecting
                !isWanted || hold != null || this !== show -> News.Status.Phase.Paused
                isLoading || isEmpty -> News.Status.Phase.Buffering
                else -> News.Status.Phase.Playing
            }

        /** Says all that is new, in the order of Rust. */
        fun speak() {
            if (!isLoaded && !isLoading) return // It waits for the end of the item before.
            val before = phase
            if (isLoaded && timelineAt == null && error == null) introduce()
            if (what.duration == null && isLoaded && timelineAt?.let { it.elapsedNow() >= LIVE_TICK } == true) sayTimeline()
            val now = phaseNow()
            val wanted = if (ad == null) rate else 1.0
            speed = if (now == News.Status.Phase.Playing) wanted else 0.0
            if (before != number to now) {
                val attempt = if (now == News.Status.Phase.Reconnecting) 1 else 0
                phase = number to now
                say(News.Status(item, number, now, attempt))
            }
            // A seek has to load, too, but that is no stall.
            val waits = now == News.Status.Phase.Buffering || now == News.Status.Phase.Reconnecting
            if (waits && !isLoading && !isStalled) stallCount++
            isStalled = waits && !isLoading
            if (this !== show || !isLoaded || isLoading || error != null) return
            // Without pictures there is nothing before the sound.
            if (!hasBegun && (what.videoSize != null || now == News.Status.Phase.Playing)) {
                hasBegun = true
                say(News.Begun(item, Duration.ZERO))
            }
            if (!hasShape) {
                hasShape = true
                if (what.videoSize != null) say(News.Decoder(item, Lane.Picture, "simulation"))
                say(News.Decoder(item, Lane.Sound, "simulation"))
                what.videoSize?.let { say(News.PictureSize(item, it.width, it.height)) }
            }
            if (answered != number) {
                answered = number
                say(News.Ready(item, number))
            }
        }

        private fun introduce() {
            sayTracks()
            sayTimeline()
            if (what.metadata != Metadata() || what.chapters.isNotEmpty()) {
                val chapters = what.chapters.map { News.About.Chapter(it.start, it.end ?: end, it.title) }
                say(News.About(item, what.metadata.tags, chapters))
            }
            if (what.metadata.sessionData.isNotEmpty()) say(News.Session(item, what.metadata.sessionData))
            if (what.metadata.artwork != null) say(News.Cover(item, ByteArray(0)))
            select(Lane.Picture, null)
            select(Lane.Sound, null)
            showSubtitles(SubtitleChoice.Automatic)
        }

        private fun sayTracks() {
            val tracks = what.tracks
            val files = files.map { Subtitle(it.label, it.language, "", it.isForced, it.isCaptions, null) }
            say(
                News.Offer(
                    item,
                    pictures = tracks.video.map { quality(it.mimeType) },
                    sounds = tracks.audio.map { quality(it.mimeType) },
                    subtitles =
                        tracks.subtitles.map { Subtitle(it.label, it.language, "", it.isForced, it.isCaptions, null) } + files,
                    missing = tracks.unsupported.map { quality(it.mimeType) },
                )
            )
        }

        /** One more file with subtitles. */
        fun add(script: Opening.Script) {
            files += script
            if (timelineAt != null) sayTracks()
        }

        /** Nobody can read this one, so the next best is shown in its place. */
        fun fail(script: Opening.Script, error: XvpException) {
            val place = files.indexOf(script)
            if (place < 0) return
            val news = News.Useless(item, place, Problem(Problem.Kind.Media))
            outbox += { it.onUseless(news, error) }
            if (text == what.tracks.subtitles.size + place) showSubtitles(SubtitleChoice.Automatic)
        }

        /** What there is to read, with the files. */
        fun subtitles(): List<Track.Subtitles> =
            what.tracks.subtitles +
                files.mapIndexed { place, file ->
                    Track.Subtitles("file-$place", file.label, null, file.language, file.isForced, file.isCaptions)
                }

        private fun quality(mimeType: String?) =
            Quality(null, mimeType, null, 0, null, null, null, Quality.Range.Sdr, isDescription = false)

        private fun sayTimeline() {
            timelineAt = timeSource.markNow()
            val isLive = what.duration == null
            // The media is longer than the part of it that plays.
            val end = what.duration ?: end
            val start = if (isLive) end - LIVE_WINDOW else Duration.ZERO
            say(News.Timeline(item, start, end, isLive, if (isLive) LIVE_DISTANCE else Duration.ZERO))
        }

        fun select(lane: Lane, choice: Int?) {
            val tracks = what.tracks
            val place = choice ?: if (lane == Lane.Picture) automaticVideo(tracks) else automaticAudio(tracks)
            val size = if (lane == Lane.Picture) tracks.video.size else tracks.audio.size
            if (place in 0 until size) say(News.Chosen(item, lane, place))
        }

        private fun automaticVideo(tracks: Tracks): Int = maxOf(tracks.video.indexOf(tracks.currentVideo), 0)

        private fun automaticAudio(tracks: Tracks): Int {
            val wanted = preferences.audioLanguages.firstNotNullOfOrNull { language ->
                tracks.audio.indices.filter { tracks.audio[it].language == language }.minByOrNull {
                    if (tracks.audio[it].isDescription == preferences.prefersAudioDescription) 0 else 1
                }
            }
            return wanted ?: maxOf(tracks.audio.indexOf(tracks.currentAudio), 0)
        }

        fun showSubtitles(choice: SubtitleChoice) {
            isAutomatic = choice == SubtitleChoice.Automatic
            val new =
                when (choice) {
                    SubtitleChoice.Automatic -> automaticSubtitles(what.tracks)
                    SubtitleChoice.Off -> null
                    is SubtitleChoice.Track -> choice.index
                }
            if (new != text) {
                text = new
                say(News.SubtitlesOn(item, new))
            }
        }

        private fun automaticSubtitles(tracks: Tracks): Int? {
            val list = tracks.subtitles
            val wish = preferences.subtitles
            val place =
                if (wish is SubtitlePreference.Always) {
                    wish.languages.firstNotNullOfOrNull { language ->
                        list.indices.filter { list[it].language == language && !list[it].isForced }.minByOrNull {
                            if (list[it].isCaptions == wish.prefersCaptions) 0 else 1
                        }
                    }
                } else if (wish == SubtitlePreference.ForcedOnly) {
                    list.indexOfFirst { it.isForced && it == tracks.currentSubtitles }
                } else {
                    list.indexOf(tracks.currentSubtitles)
                }
            return place?.takeIf { it >= 0 }
        }

        fun leaveAd() {
            if (ad == null) return
            ad = null
            say(News.Ad(item, null))
        }

        /** How long until something happens by itself. Null if nothing will. */
        fun rest(): Duration? {
            if (error != null) return null
            if (isLoading) return missing.takeIf { network == Network.Good }
            val tick = timelineAt?.takeIf { what.duration == null }?.let { LIVE_TICK - it.elapsedNow() }
            if (speed == 0.0 || ad != null) return tick
            val places = buildList {
                add(end)
                repeated?.let { add(it.endInclusive) }
                if (network != Network.Good) add(loadedUntil)
                if (ready != null) add(end - headStart)
            }
            val next = places.filter { it > position }.minOrNull()
            // A clock can be a moment too early, and then it needs another one.
            val move = next?.let { ((it - position) / speed).coerceAtLeast(1.milliseconds) }
            return listOfNotNull(tick, move).minOrNull()
        }

        fun moment(): Moment =
            Moment(
                number = placed,
                position = position,
                mark = mark,
                speed = if (ad == null) speed else 0.0,
                loadedFrom = loadedFrom,
                loadedUntil = loadedUntil,
                end = if (what.duration == null) Duration.INFINITE else end,
                isLoading = network == Network.Good && isLoaded && !isLoading,
                adPosition = adPosition.takeIf { ad != null },
                adSpeed = speed,
            )
    }

    /** Where an item was at a [mark]. From there everybody can find out where it is. */
    private class Moment(
        val number: Int,
        private val position: Duration,
        private val mark: ComparableTimeMark,
        private val speed: Double,
        private val loadedFrom: Duration,
        private val loadedUntil: Duration,
        private val end: Duration,
        private val isLoading: Boolean,
        private val adPosition: Duration?,
        private val adSpeed: Double,
    ) {
        fun position(): Duration = minOf(position + mark.elapsedNow() * speed, if (isLoading) end else loadedUntil)

        fun loadedUntil(): Duration =
            if (isLoading) minOf(end, maxOf(loadedUntil, position() + AHEAD)) else loadedUntil

        fun loaded(): Loaded {
            val until = loadedUntil()
            return Loaded(
                parts = if (until > loadedFrom) listOf(loadedFrom..until) else emptyList(),
                adPosition = adPosition?.let { it + mark.elapsedNow() * adSpeed },
            )
        }
    }

    /** Remembers what the test has given, so nobody has to guess it from the news. */
    private inner class Memory : Interpreter() {
        private fun <T> about(item: Int, read: Show.() -> T): T? =
            synchronized(lock) { listOfNotNull(before, show, ready).find { it.item == item }?.read() }

        override fun tracks(news: News.Offer): Offered =
            about(news.item) {
                with(what.tracks) {
                    // Here each of them can be the second one, so a test needs no files for that.
                    val inside = subtitles.size
                    Offered(
                        video,
                        audio = audio,
                        subtitles = subtitles(),
                        inside = inside,
                        unsupported = unsupported,
                        second = subtitles.indices.toSet(),
                    )
                }
            } ?: super.tracks(news)

        override fun metadata(news: News.About?, sessionData: List<SessionData>): Metadata =
            news?.let { about(it.item) { what.metadata } } ?: super.metadata(news, sessionData)

        override fun chapters(news: News.About): List<Chapter> =
            about(news.item) { what.chapters } ?: super.chapters(news)

        override fun cues(news: News.Cues, before: List<Cue>): List<Cue> =
            about(news.item) { cues } ?: super.cues(news, before)

        override fun ad(spot: News.Ad.Spot): Ad =
            synchronized(lock) { show?.ad?.takeIf { it.id == spot.id } } ?: super.ad(spot)
    }

    private companion object {
        val START = Instant.parse("2026-01-01T00:00:00Z")

        /** So much is loaded ahead, and so much stays behind. */
        val AHEAD = 10.seconds
        val BEHIND = 30.seconds

        /** So much time the next item has to load. */
        val HEAD_START = 10.seconds

        /** How much of a live stream can be seen again, how far from its end it plays, and how often it says so. */
        val LIVE_WINDOW = 30.minutes
        val LIVE_DISTANCE = 10.seconds
        val LIVE_TICK = 2.seconds

        /** How long a picture is on the screen. */
        val PICTURE = 40.milliseconds
    }
}
