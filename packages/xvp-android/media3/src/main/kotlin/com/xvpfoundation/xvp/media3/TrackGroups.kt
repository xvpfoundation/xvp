@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.ColorInfo
import androidx.media3.common.Format
import androidx.media3.common.MimeTypes
import androidx.media3.common.TrackGroup
import androidx.media3.common.Tracks as Media3Tracks
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.DynamicRange
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.Tracks

/**
 * The tracks of an item for Media3. The qualities of the picture are one group, because the player changes between
 * them. Each language is a group of its own, because only the viewer does.
 */
internal class TrackGroups(val tracks: Tracks) {
    private val members = ArrayList<List<Track>>()

    val media3: Media3Tracks =
        Media3Tracks(
            buildList {
                if (tracks.video.isNotEmpty()) {
                    val only = tracks.selectedVideo
                    add(group("video", tracks.video) { only == null || it == only })
                }
                tracks.audio.forEach { add(group("audio/${it.id}", listOf(it)) { it == tracks.currentAudio }) }
                tracks.subtitles.forEach {
                    val isShown = it == tracks.currentSubtitles || it == tracks.secondSubtitles
                    add(group("text/${it.id}", listOf(it)) { isShown })
                }
                tracks.unsupported.forEach {
                    add(group("unsupported/${it.id}", listOf(it), C.FORMAT_UNSUPPORTED_SUBTYPE) { false })
                }
            }
        )

    private fun group(
        id: String,
        tracks: List<Track>,
        support: Int = C.FORMAT_HANDLED,
        isSelected: (Track) -> Boolean,
    ): Media3Tracks.Group {
        members += tracks
        val formats = tracks.map { it.format() }.toTypedArray()
        return Media3Tracks.Group(
            TrackGroup(id, *formats),
            /* adaptiveSupported= */ tracks.size > 1,
            IntArray(tracks.size) { support },
            BooleanArray(tracks.size) { isSelected(tracks[it]) },
        )
    }

    /** What an app means that names this group. Null if the item does not have it. */
    fun track(group: TrackGroup, index: Int): Track? {
        val place = media3.groups.indexOfFirst { it.mediaTrackGroup == group }
        return members.getOrNull(place)?.getOrNull(index)
    }

    /** The group that has [track], and its place there. */
    fun find(track: Track): Pair<TrackGroup, Int>? {
        val place = members.indexOfFirst { track in it }
        return if (place < 0) null else media3.groups[place].mediaTrackGroup to members[place].indexOf(track)
    }
}

private fun Track.format(): Format {
    val format = Format.Builder().setId(id).setLabel(label)
    when (this) {
        is Track.Video ->
            format
                .setSampleMimeType(mimeTypeOf(C.TRACK_TYPE_VIDEO, MimeTypes.VIDEO_UNKNOWN))
                .setWidth(size?.width ?: Format.NO_VALUE)
                .setHeight(size?.height ?: Format.NO_VALUE)
                .setFrameRate(frameRate ?: Format.NO_VALUE.toFloat())
                .setPeakBitrate(bitrate.bits())
                .setColorInfo(dynamicRange.colorInfo())
        is Track.Audio ->
            format
                .setSampleMimeType(mimeTypeOf(C.TRACK_TYPE_AUDIO, MimeTypes.AUDIO_UNKNOWN))
                .setLanguage(language)
                .setChannelCount(channels ?: Format.NO_VALUE)
                .setPeakBitrate(bitrate.bits())
                .setRoleFlags(
                    when {
                        isDescription -> C.ROLE_FLAG_DESCRIBES_VIDEO
                        isTranslation -> C.ROLE_FLAG_DUB
                        else -> C.ROLE_FLAG_MAIN
                    }
                )
        is Track.Subtitles ->
            format
                .setSampleMimeType(mimeTypeOf(C.TRACK_TYPE_TEXT, MimeTypes.TEXT_UNKNOWN))
                .setLanguage(language)
                .setSelectionFlags(if (isForced) C.SELECTION_FLAG_FORCED else 0)
                .setRoleFlags(if (isCaptions) CAPTION_ROLES else C.ROLE_FLAG_SUBTITLE)
    }
    return format.build()
}

/** Media3 finds out by the MIME type whether something is sound, and forgets a group without a type that it knows. */
private fun Track.mimeTypeOf(type: Int, unknown: String): String =
    mimeType?.takeIf { MimeTypes.getTrackType(it) == type } ?: unknown

private fun Long?.bits(): Int = this?.coerceIn(0, Int.MAX_VALUE.toLong())?.toInt() ?: Format.NO_VALUE

private fun DynamicRange.colorInfo(): ColorInfo? {
    val transfer =
        when (this) {
            DynamicRange.Sdr -> return null
            DynamicRange.Hlg -> C.COLOR_TRANSFER_HLG
            else -> C.COLOR_TRANSFER_ST2084
        }
    return ColorInfo.Builder()
        .setColorSpace(C.COLOR_SPACE_BT2020)
        .setColorRange(C.COLOR_RANGE_LIMITED)
        .setColorTransfer(transfer)
        .build()
}
