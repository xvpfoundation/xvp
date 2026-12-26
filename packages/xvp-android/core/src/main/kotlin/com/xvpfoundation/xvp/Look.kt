package com.xvpfoundation.xvp

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import kotlin.time.Clock
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** Media that is open, but never plays. That is what the [MediaInspector] looks at. */
internal class Look(context: Context, loader: MediaLoader, files: LocalFiles) : Deck.Listener {

    /** What is known about the media so far. */
    data class Found(
        val timeline: News.Timeline? = null,
        val offered: Offered = Offered(),
        val about: News.About? = null,
        val sessionData: List<SessionData> = emptyList(),
        val cover: News.Cover? = null,
        /** How a decoder shows the pictures. */
        val size: VideoSize? = null,
        val preview: News.Preview? = null,
        /** Whether its parts are known, so that one can go to a place. */
        val isLoaded: Boolean = false,
        /** Whether it could play now, and has said all about itself. */
        val isReady: Boolean = false,
        val failure: XvpException? = null,
    ) {
        /** Where a viewer could go: the media, or the part of it that the app has named. */
        fun range(clip: ClosedRange<Duration>?): ClosedRange<Duration> {
            val timeline = timeline ?: return Duration.ZERO..Duration.ZERO
            // A broken file can say that it ends before it begins.
            val end = maxOf(timeline.start, timeline.end)
            if (clip == null) return timeline.start..end
            val start = clip.start.coerceIn(timeline.start, end)
            return start..clip.endInclusive.coerceIn(start, end)
        }
    }

    private val found = MutableStateFlow(Found())

    private val onMistake = CoroutineExceptionHandler { _, error ->
        logError("There is a mistake in XVP", error)
        found.update { it.copy(failure = XvpException.Internal(error.javaClass.name, error)) }
    }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO + onMistake)
    private val turn = Dispatchers.IO.limitedParallelism(1, "xvp.look")
    private val isOnline = MutableStateFlow(true)
    private val deck =
        Deck(context, AudioOptions().attributes, loader, files, isOnline, scope, turn, listener = this, SILENT)
    private val sheets = Sheets()

    /** Counts the pictures that were asked for. */
    private var questions = 0

    /**
     * Opens it, and returns when it could play, or cannot. Whoever only wants the picture at [start] does not wait for so
     * long: at the end there is nothing left that could play.
     */
    suspend fun open(media: Media, start: Duration?): Found {
        val date = Clock.System.now().toEpochMilliseconds().milliseconds
        // Nobody watches this. So there are no ads, and nobody hears of a viewer.
        val opening = media.opening(ITEM, start).copy(date = date, playsAds = false, clientData = null)
        post { deck.open(media, opening) }
        return found.first { it.isReady || start != null && it.isLoaded || it.failure != null }
    }

    /** The picture at this place, or null. */
    suspend fun picture(position: Duration, size: Int): Bitmap? {
        val number = ++questions
        post { deck.send(Command.Preview(number, position, size)) }
        val found = found.first { it.preview?.number == number || it.failure != null }
        if (found.failure != null) throw found.failure
        return when (val picture = found.preview?.picture) {
            null -> null
            is News.Preview.Cell -> sheets.cut(picture)?.within(size)
            is News.Preview.Pixels -> picture.toBitmap()
        }
    }

    /** Many films begin in the dark. So this looks at some places until there is something to see. */
    suspend fun pictureWithLight(range: ClosedRange<Duration>, size: Int): Bitmap? {
        var last: Bitmap? = null
        for (share in PLACES) {
            last = picture(range.start + (range.endInclusive - range.start) * share, size) ?: continue
            if (!last.isDark) break
        }
        return last
    }

    /** The size of the pictures as a viewer sees them. If the media has not said it, only a decoder knows. */
    suspend fun sizeOfPictures(): VideoSize? {
        val nowhere = Placeholder.open() ?: return null
        try {
            deck.show(nowhere)
            return withTimeoutOrNull(PATIENCE) { found.first { it.size != null || it.failure != null } }?.size
        } finally {
            deck.show(null)
            nowhere.leave()
        }
    }

    /** Returns when nothing is left. */
    suspend fun close() {
        scope.cancel()
        deck.close()
        sheets.clear()
        scope.coroutineContext.job.join()
        deck.awaitClosed()
    }

    override fun onNews(news: News): Unit =
        found.update {
            when (news) {
                is News.Timeline -> it.copy(timeline = news)
                is News.Offer -> it.copy(offered = news.tracks())
                is News.About -> it.copy(about = news)
                is News.Session -> it.copy(sessionData = news.data)
                is News.Cover -> it.copy(cover = news)
                is News.PictureSize -> it.copy(size = VideoSize(news.width, news.height))
                is News.Preview -> it.copy(preview = news)
                is News.Status -> it.copy(isLoaded = it.isLoaded || news.phase != News.Status.Phase.Loading)
                is News.Ready -> it.copy(isReady = true)
                else -> it
            }
        }

    override fun onFailed(item: Int, number: Int, error: XvpException): Unit = found.update { it.copy(failure = error) }

    override fun onRecovered(item: Int, error: XvpException): Unit = Unit

    override fun onUseless(news: News.Useless, error: XvpException): Unit = Unit

    private fun post(work: () -> Unit) {
        val _ = scope.launch(turn) { work() }
    }

    private companion object {
        /** There is no other. */
        const val ITEM = 1

        /** Nobody hears it. */
        val SILENT = listOf(NativePlayer.Role.Engine, NativePlayer.Role.Pictures)

        /** Where to look for a picture, as parts of the media. */
        val PLACES = listOf(0.1, 0.25, 0.5, 0.75)

        /** A decoder that shows nothing for so long never will. */
        val PATIENCE = 3.seconds
    }
}

/** The same picture, made smaller if one of its sides is longer than this. */
private fun Bitmap.within(size: Int): Bitmap {
    val longer = maxOf(width, height)
    if (longer <= size) return this
    return Bitmap.createScaledBitmap(this, maxOf(1, width * size / longer), maxOf(1, height * size / longer), true)
}

/** Whether there is next to nothing to see. A few points are enough to find that out. */
private val Bitmap.isDark: Boolean
    get() {
        val points = 16
        val bright =
            (0 until points * points).count { point ->
                val color = getPixel(point % points * width / points, point / points * height / points)
                maxOf(Color.red(color), Color.green(color), Color.blue(color)) > 40
            }
        return bright < points
    }
