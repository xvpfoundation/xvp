package com.xvpfoundation.xvp

import android.graphics.Bitmap
import kotlin.math.abs
import kotlin.time.ComparableTimeMark
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import kotlinx.coroutines.Job

/**
 * One opening of an item: the one that is open, or the one that comes next. News go to the item that they belong to, so
 * nothing of the next one is seen too early. The lock of the [PlayerCore] guards it.
 *
 * @param before what the viewer had chosen, if the same item opens again after a failure
 */
internal class OpenItem(entry: Entry, now: ComparableTimeMark, before: Choices? = null) {

    val key: Entry.Key = entry.key

    var media: Media = entry.media

    /** What the engine has heard. Null before that. */
    var opening: Opening? = null

    /** The name that the engine has for it. */
    val number: Int?
        get() = opening?.item

    val isOpen: Boolean
        get() = opening != null

    /** Whether the engine has surely left the item before. Until then its position is that of the other one. */
    var isThere = false

    /** Whether it has followed the item before by itself, so that nobody expects to wait for it. */
    var isSequel = false
        private set

    /** The shape of the last picture of the item before. It is still on the screen when this one follows by itself. */
    var lastSize: VideoSize? = null

    /** Where the last command goes that moves. Null for where the media wants to start. */
    var goal: Duration? = null

    /** The last seek or step, or 0. */
    var seek = 0

    /** The last command whose picture is on the screen, or whose sound can be heard. */
    var arrived = 0

    var report = Report()

    /** Why it is over. The status follows. */
    var error: XvpException? = null

    val choices = Choices(before)

    var viewing = Viewing(now)

    /** What has happened before anybody has seen the item. Nobody hears of it unless it opens. */
    val events = ArrayList<PlayerEvent>()

    /** Looks for the place where the viewer has stopped last time. The engine hears of the item afterwards. */
    var search: Job? = null

    /** Finds out what the file is called. */
    var namer: Job? = null

    /** Loads the picture of [Media.artwork], or makes one of the [cover]. */
    var painter: Job? = null
    var cover: News.Cover? = null
    var artwork: Bitmap? = null

    var timeline: News.Timeline? = null
        private set

    var startDate: Instant? = null
        private set

    var videoSize: VideoSize? = null
        private set

    var ad: Ad? = null
        private set

    var cues = emptyList<Cue>()
        private set

    var videoDecoder: String? = null
        private set

    var audioDecoder: String? = null
        private set

    // What the file says.
    private var fileMetadata = Metadata()

    /** What a radio station plays, as it has said last. */
    var song: String? = null
        private set

    private var fileChapters = emptyList<Chapter>()

    private var sessionData = emptyList<SessionData>()

    /** Chapters of the app take the place of those in the file. */
    val chapters: List<Chapter>
        get() = media.chapters.ifEmpty { fileChapters }

    /** The last answer of [metadata]. */
    private var metadata = Metadata()

    private var hasTrack = false

    /** Whether the file has said all about itself, which it does before the first track is chosen. */
    private val isRead: Boolean
        get() = hasTrack || report.isReady || error != null

    /** For the app. It is the same object as long as nothing is different. */
    fun metadata(): Metadata {
        val new =
            Metadata(
                // Nobody sees a name that is gone a moment later.
                title = media.title ?: fileMetadata.title ?: key.name?.takeIf { isRead },
                artist = media.artist ?: fileMetadata.artist,
                album = media.album ?: fileMetadata.album,
                artwork = artwork,
                tags = fileMetadata.tags,
                sessionData = sessionData,
            )
        if (new != metadata) metadata = new
        return metadata
    }

    /** How long the media is. */
    val duration: Duration?
        get() = timeline?.takeIf { !it.isLive }?.let { it.end - it.start }

    /** Whether it has no picture, as a song. A film has none either while nobody looks, but it has the track. */
    val isSound: Boolean
        get() = videoSize == null && !choices.hasVideo

    /** Where a viewer can go: the media, or the part of it that [Media.clip] names. */
    val range: ClosedRange<Duration>
        get() {
            val clip = media.clip
            val timeline = timeline
            return when {
                timeline == null && clip != null && clip.endInclusive.isFinite() ->
                    clip.start..maxOf(clip.start, clip.endInclusive)
                timeline == null -> Duration.ZERO..Duration.ZERO
                clip == null -> timeline.start..timeline.end
                else -> {
                    val start = clip.start.coerceIn(timeline.start, timeline.end)
                    start..clip.endInclusive.coerceIn(start, timeline.end)
                }
            }
        }

    /** The last place of a live stream that has enough behind it to play on. Null if it is not live. */
    val liveEdge: Duration?
        get() = timeline?.takeIf { it.isLive }?.let { maxOf(it.start, it.end - it.distance) }

    /** The place to open the item again if it was at [position]. Whoever was live is live again. */
    fun again(position: Duration): Duration =
        if (liveEdge?.let { it - position < NOW } == true) Duration.INFINITE else position

    /** Where a command can go. Without a timeline only the clip says where that is, and Rust finds the rest out. */
    fun nearest(position: Duration): Duration {
        val first = if (timeline == null) media.clip?.start ?: Duration.ZERO else range.start
        val last = if (timeline == null) media.clip?.endInclusive ?: Duration.INFINITE else liveEdge ?: range.endInclusive
        return position.coerceIn(first, maxOf(first, last))
    }

    /** The nearest part to repeat that the item has, and that is long enough. */
    fun repeatable(part: ClosedRange<Duration>): ClosedRange<Duration> {
        val last = nearest(Duration.INFINITE)
        val start = nearest(minOf(part.start, last - SHORTEST_PART))
        val end = start + SHORTEST_PART
        return start..part.endInclusive.coerceIn(end, maxOf(last, end))
    }

    fun hear(news: News, interpreter: Interpreter) {
        when (news) {
            // A broken file can say that it ends before it begins.
            is News.Timeline -> timeline = if (news.end < news.start) news.copy(end = news.start) else news
            is News.Date -> startDate = news.date?.let { Instant.fromEpochSeconds(0) + it }
            is News.Offer -> choices.offer(interpreter.tracks(news))
            is News.Chosen -> {
                choices.hear(news)
                hasTrack = true
            }
            is News.SubtitlesOn -> choices.hear(news)
            is News.Mute -> choices.hearMute()
            is News.Cues -> cues = interpreter.cues(news, cues).frozen()
            is News.About -> {
                song = news.tags[SONG]
                fileMetadata = interpreter.metadata(news)
                fileChapters = interpreter.chapters(news).frozen()
            }
            is News.Session -> sessionData = news.data
            is News.Cover -> cover = news
            is News.PictureSize -> {
                // Another quality has the same shape, but for a rounded pixel. A layout must not twitch for that.
                val new = VideoSize(news.width, news.height)
                val isSame = videoSize?.let { abs(new.aspectRatio / it.aspectRatio - 1) < SAME_SHAPE } == true
                if (!isSame) videoSize = new
            }
            is News.Decoder -> if (news.lane == Lane.Picture) videoDecoder = news.name else audioDecoder = news.name
            is News.Ad -> ad = news.ad?.let(interpreter::ad)
            // The core looks at these, or they are answers to somebody else.
            else -> Unit
        }
    }

    /** It comes by itself when [before] is over. */
    fun follow(before: OpenItem?) {
        isSequel = true
        lastSize = before?.videoSize
    }

    /** Nothing is to be heard any more. */
    fun silence() {
        cues = emptyList()
    }

    companion object {
        /** What radio stations call the name of a song. */
        const val SONG = "StreamTitle"

        private const val SAME_SHAPE = 0.03f

        private val NOW = 10.seconds
        private val SHORTEST_PART = 100.milliseconds
    }
}
