@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import androidx.annotation.OptIn
import androidx.media3.common.AdPlaybackState
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.SimpleBasePlayer.MediaItemData
import androidx.media3.common.SimpleBasePlayer.PeriodData
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.Ad
import kotlin.time.Duration
import kotlin.time.Instant

/**
 * What is known of an item. Media3 counts from the start of a window, and XVP by the times of the media. So the window
 * begins at the start of [range], in a period that begins at zero.
 *
 * @param range where a viewer can go. Null before the media says it
 * @param liveEdge null if it is not live
 * @param startDate the date at position zero
 * @param metadata null to take that of [item]
 * @param adAt which place the ad interrupts
 */
internal data class Details(
    val item: MediaItem,
    val range: ClosedRange<Duration>?,
    val isLive: Boolean = false,
    val liveEdge: Duration? = null,
    val startDate: Instant? = null,
    val tracks: Tracks = Tracks.EMPTY,
    val metadata: MediaMetadata? = null,
    val ad: Ad? = null,
    val adAt: Duration = Duration.ZERO,
) {
    /** Null if nobody knows, or if it never ends. */
    val length: Duration?
        get() = range?.run { endInclusive - start }?.takeIf { it.isFinite() }

    fun data(uid: Any): MediaItemData {
        val start = range?.start ?: Duration.ZERO
        val data =
            MediaItemData.Builder(uid)
                .setMediaItem(item)
                .setMediaMetadata(metadata)
                .setTracks(tracks)
                // XVP goes everywhere, also before it has loaded anything.
                .setIsSeekable(true)
                .setIsDynamic(isLive || range == null)
                .setIsPlaceholder(range == null)
                .setDurationUs(length.us())
                .setPositionInFirstPeriodUs(maxOf(start, Duration.ZERO).inWholeMicroseconds)
                .setPeriods(listOf(period(uid)))
        if (isLive) {
            data.setLiveConfiguration(item.liveConfiguration)
            val edge = liveEdge?.let { (it - start).coerceIn(Duration.ZERO, length) }
            if (edge != null) data.setDefaultPositionUs(edge.inWholeMicroseconds)
            startDate?.let { data.setWindowStartTimeMs((it + start).toEpochMilliseconds()) }
        }
        return data.build()
    }

    private fun period(uid: Any): PeriodData {
        // The end of a live stream is not known, however long its window is.
        val end = range?.endInclusive?.takeIf { it.isFinite() && !isLive }
        return PeriodData.Builder(uid)
            .setDurationUs(end.us())
            .setIsPlaceholder(range == null)
            .setAdPlaybackState(ad?.state(uid) ?: AdPlaybackState.NONE)
            .build()
    }

    private fun Ad.state(uid: Any): AdPlaybackState {
        // The count comes from a server, and Media3 throws if it cannot be true.
        val durations = LongArray(maxOf(count, index + 1)) { if (it == index) duration.us() else C.TIME_UNSET }
        return AdPlaybackState(uid, adAt.inWholeMicroseconds)
            .withAdCount(0, durations.size)
            .withAdDurationsUs(0, *durations)
    }
}

private fun Duration.coerceIn(start: Duration, end: Duration?): Duration =
    if (end == null) maxOf(start, this) else maxOf(start, minOf(this, end))

private fun Duration?.us(): Long = this?.inWholeMicroseconds ?: C.TIME_UNSET
