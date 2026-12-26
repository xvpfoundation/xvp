package com.xvpfoundation.xvp

import kotlin.math.min

/** What the device and its viewer add to the [PlaybackPreferences]. */
internal data class Surroundings(
    /** The languages of the viewer, the best one first. */
    val languages: List<String> = emptyList(),
    /** Whether the network costs money. */
    val isMetered: Boolean = false,
    /** Whether the display can show it. */
    val showsHdr: Boolean = false,
    /** Whether captions are on for everything. */
    val wantsCaptions: Boolean = false,
    /** The language for them. Null for [languages]. */
    val captionLanguage: String? = null,
    /** Whether to hear what can be seen. */
    val wantsDescription: Boolean = false,
    /** Whether the display may go dark for a moment to refresh in step with a film. */
    val matchesFrameRate: Boolean = false,
)

/** What Rust chooses by. */
internal fun PlaybackPreferences.wishes(surroundings: Surroundings, view: ViewSize?): Wishes {
    val limits = listOfNotNull(maxHeight, maxHeightOnMetered.takeIf { surroundings.isMetered })
    return Wishes(
        languages = audioLanguages.ifEmpty { surroundings.languages },
        hasDescription = prefersAudioDescription || surroundings.wantsDescription,
        subtitles = subtitles.rules(surroundings),
        maxHeight = limits.reduceOrNull(::min),
        maxBitrate = maxBitrate,
        allowsHdr = allowsHdr && surroundings.showsHdr,
        surface = view?.let { it.width to it.height },
        liveDistance = liveDistance,
        history = liveReplay.inWholeSeconds.toInt(),
        prefersSoftware = prefersSoftware,
        matchesFrameRate = matchesFrameRate && surroundings.matchesFrameRate,
    )
}

private fun SubtitlePreference.rules(surroundings: Surroundings): SubtitleRules =
    when (this) {
        SubtitlePreference.System ->
            if (surroundings.wantsCaptions) {
                SubtitleRules(
                    languages = (listOfNotNull(surroundings.captionLanguage) + surroundings.languages).distinct(),
                    always = true,
                    prefersCaptions = true,
                )
            } else {
                SubtitleRules(surroundings.languages)
            }
        SubtitlePreference.ForcedOnly -> SubtitleRules(surroundings.languages, onlyForced = true)
        is SubtitlePreference.Always ->
            SubtitleRules(
                languages = languages.ifEmpty { surroundings.languages },
                always = true,
                prefersCaptions = prefersCaptions,
            )
    }
