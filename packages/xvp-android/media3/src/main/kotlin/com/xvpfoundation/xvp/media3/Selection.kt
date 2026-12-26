@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.TrackSelectionParameters
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.PlaybackPreferences
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.SubtitlePreference
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.XvpPlayer

/**
 * What to play of an item, in the words of Media3. An app hands over everything at once there. So this looks for what
 * is different, and leaves the rest as the viewer or the app has chosen it with the player itself.
 */
internal class Selection(private val player: XvpPlayer) {
    /** With everything that XVP has no word for, so that an app finds it again. */
    private var asked = TrackSelectionParameters.DEFAULT

    /** What counted before the app has chosen a track, for when it takes that back. */
    private var audioBefore: PlaybackPreferences? = null
    private var subtitlesBefore: SubtitlePreference? = null

    /** What is true now. */
    fun parameters(state: PlayerState, groups: TrackGroups): TrackSelectionParameters {
        val preferences = state.preferences
        val parameters =
            asked
                .buildUpon()
                .setMaxVideoSize(asked.maxVideoWidth, preferences.maxHeight ?: Int.MAX_VALUE)
                .setMaxVideoBitrate((preferences.maxBitrate ?: Long.MAX_VALUE).coerceAtMost(NO_LIMIT).toInt())
                .setPreferredAudioLanguages(*preferences.audioLanguages.toTypedArray())
                .setPreferredAudioRoleFlags(if (preferences.prefersAudioDescription) C.ROLE_FLAG_DESCRIBES_VIDEO else 0)
                // There is no way to play without sound or picture. An app that wants that mutes, or takes its view
                // away.
                .setTrackTypeDisabled(C.TRACK_TYPE_VIDEO, false)
                .setTrackTypeDisabled(C.TRACK_TYPE_AUDIO, false)
                .clearOverrides()
        parameters.takeOver(preferences.subtitles)
        state.tracks.selectedVideo?.let(groups::find)?.let { (group, index) ->
            parameters.addOverride(TrackSelectionOverride(group, index))
        }
        for (override in asked.overrides.values) {
            val track = override.track(groups)
            val isTrue = track != null && (track == state.tracks.currentAudio || track == state.tracks.currentSubtitles)
            if (isTrue) parameters.addOverride(override)
        }
        return parameters.build()
    }

    private fun TrackSelectionParameters.Builder.takeOver(subtitles: SubtitlePreference) {
        val always = subtitles as? SubtitlePreference.Always
        val isOff = subtitles == SubtitlePreference.ForcedOnly
        setPreferredTextLanguages(*always?.languages.orEmpty().toTypedArray())
        setPreferredTextRoleFlags(if (always?.prefersCaptions == true) CAPTION_ROLES else 0)
        // Media3 has two ways to say "off". An app that has used one of them takes that back later, and not the other
        // one.
        val isDisabled = isOff && C.TRACK_TYPE_TEXT in asked.disabledTrackTypes
        setTrackTypeDisabled(C.TRACK_TYPE_TEXT, isDisabled)
        // This is what its menu does. The forced ones stay, as with XVP.
        setIgnoredTextSelectionFlags(if (isOff && !isDisabled) NOT_FORCED else 0)
    }

    fun select(wanted: TrackSelectionParameters, state: PlayerState, groups: TrackGroups) {
        val before = parameters(state, groups)
        asked = wanted
        selectVideo(wanted, before, state, groups)
        selectAudio(wanted, before, state, groups)
        selectSubtitles(wanted, before, state, groups)
    }

    private fun selectVideo(
        wanted: TrackSelectionParameters,
        before: TrackSelectionParameters,
        state: PlayerState,
        groups: TrackGroups,
    ) {
        if (wanted.maxVideoHeight != before.maxVideoHeight || wanted.maxVideoBitrate != before.maxVideoBitrate) {
            player.updatePreferences {
                it.copy(
                    maxHeight = wanted.maxVideoHeight.limit(),
                    maxBitrate = wanted.maxVideoBitrate.limit()?.toLong(),
                )
            }
        }
        // Several qualities are a wish that the player chooses among them, which it does best among all.
        val video = wanted.chosen<Track.Video>(groups)
        if (video != state.tracks.selectedVideo) player.selectVideo(video)
    }

    private fun selectAudio(
        wanted: TrackSelectionParameters,
        before: TrackSelectionParameters,
        state: PlayerState,
        groups: TrackGroups,
    ) {
        val audio = wanted.chosen<Track.Audio>(groups)
        val hadAudio = before.chosen<Track.Audio>(groups) != null
        val hasNewWishes =
            wanted.preferredAudioLanguages != before.preferredAudioLanguages ||
                wanted.preferredAudioRoleFlags != before.preferredAudioRoleFlags
        when {
            audio != null -> {
                if (!hadAudio) audioBefore = state.preferences
                if (audio != state.tracks.currentAudio) player.selectAudio(audio)
            }
            hasNewWishes ->
                player.updatePreferences {
                    it.copy(
                        audioLanguages = wanted.preferredAudioLanguages,
                        prefersAudioDescription = wanted.preferredAudioRoleFlags has C.ROLE_FLAG_DESCRIBES_VIDEO,
                    )
                }
            // Otherwise it is about something else. In the next item, say, nothing is chosen, and the language stays.
            hadAudio -> {
                val back = audioBefore ?: return
                player.updatePreferences {
                    it.copy(
                        audioLanguages = back.audioLanguages,
                        prefersAudioDescription = back.prefersAudioDescription,
                    )
                }
            }
        }
    }

    private fun selectSubtitles(
        wanted: TrackSelectionParameters,
        before: TrackSelectionParameters,
        state: PlayerState,
        groups: TrackGroups,
    ) {
        val subtitles = wanted.chosen<Track.Subtitles>(groups)
        val isDisabled = C.TRACK_TYPE_TEXT in wanted.disabledTrackTypes
        val hasWishes = wanted.preferredTextLanguages.isNotEmpty() || wanted.preferredTextRoleFlags != 0
        val isIgnored = !hasWishes && wanted.ignoredTextSelectionFlags has C.SELECTION_FLAG_DEFAULT
        val isOff = isDisabled || subtitles == null && isIgnored
        val wasOff = state.preferences.subtitles == SubtitlePreference.ForcedOnly
        val hadSubtitles = before.chosen<Track.Subtitles>(groups) != null
        val hasNewWishes =
            wanted.preferredTextLanguages != before.preferredTextLanguages ||
                wanted.preferredTextRoleFlags != before.preferredTextRoleFlags
        // Neither a track nor "off" is what the app goes back to.
        if ((isOff || subtitles != null) && !wasOff && !hadSubtitles) subtitlesBefore = state.preferences.subtitles
        when {
            isOff -> if (!wasOff) player.selectSubtitles(null)
            subtitles != null -> if (subtitles != state.tracks.currentSubtitles) player.selectSubtitles(subtitles)
            hasWishes && (hasNewWishes || wasOff) -> {
                val captions = wanted.preferredTextRoleFlags has CAPTION_ROLES
                val always = SubtitlePreference.Always(wanted.preferredTextLanguages, captions)
                player.updatePreferences { it.copy(subtitles = always) }
            }
            hasNewWishes || wasOff || hadSubtitles -> {
                val back = subtitlesBefore?.takeIf { wasOff || hadSubtitles } ?: SubtitlePreference.System
                player.updatePreferences { it.copy(subtitles = back) }
            }
        }
    }
}

/** The one track of this kind that an app has picked. */
private inline fun <reified T : Track> TrackSelectionParameters.chosen(groups: TrackGroups): T? =
    overrides.values.firstNotNullOfOrNull { it.track(groups) as? T }

private fun TrackSelectionOverride.track(groups: TrackGroups): Track? =
    trackIndices.singleOrNull()?.let { groups.track(mediaTrackGroup, it) }

private fun Int.limit(): Int? = takeIf { it != Int.MAX_VALUE }

/** The highest number that Media3 can say. It means that there is no limit. */
private const val NO_LIMIT = Int.MAX_VALUE.toLong()

private const val NOT_FORCED = C.SELECTION_FLAG_DEFAULT or C.SELECTION_FLAG_AUTOSELECT
