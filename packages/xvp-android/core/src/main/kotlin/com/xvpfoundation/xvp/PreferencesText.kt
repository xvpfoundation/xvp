package com.xvpfoundation.xvp

import java.net.URLDecoder
import java.net.URLEncoder
import kotlin.time.Duration

// The text of [PlaybackPreferences.encode], such as "1&audioLanguages=de,en&maxHeight=1080". It has to be readable for
// ever, so a name in it never changes, and never means something else.

/** Another number is another way to write it, which this release cannot read. */
private const val FORMAT = "1"

private const val ALWAYS = "always"
private const val FORCED = "forced"

/** Names only what is not as usual. So an app follows a release that has better defaults. */
internal fun PlaybackPreferences.toText(): String {
    val usual = PlaybackPreferences()
    val subtitles = subtitles
    val always = subtitles as? SubtitlePreference.Always
    val parts =
        listOf(
            "audioLanguages" to audioLanguages.toText(),
            "subtitles" to
                when (subtitles) {
                    SubtitlePreference.System -> null
                    SubtitlePreference.ForcedOnly -> FORCED
                    is SubtitlePreference.Always -> ALWAYS
                },
            "subtitleLanguages" to always?.languages?.toText(),
            "prefersCaptions" to always?.prefersCaptions?.takeIf { it },
            "prefersAudioDescription" to prefersAudioDescription.takeIf { it != usual.prefersAudioDescription },
            "maxHeight" to maxHeight,
            "maxHeightOnMetered" to maxHeightOnMetered,
            "maxBitrate" to maxBitrate,
            "allowsHdr" to allowsHdr.takeIf { it != usual.allowsHdr },
            "liveDistance" to liveDistance?.toIsoString(),
            "liveReplay" to liveReplay.takeIf { it != usual.liveReplay }?.toIsoString(),
            "prefersSoftware" to prefersSoftware.takeIf { it != usual.prefersSoftware },
            "skipsFailedItems" to skipsFailedItems.takeIf { it != usual.skipsFailedItems },
            "matchesFrameRate" to matchesFrameRate.takeIf { it != usual.matchesFrameRate },
        )
    return (listOf(FORMAT) + parts.filter { it.second != null }.map { (name, value) -> "$name=$value" }).joinToString("&")
}

/** Null if somebody else has written this [text]. */
internal fun preferencesOf(text: String): PlaybackPreferences? {
    val parts = text.split('&')
    if (parts.first() != FORMAT) return null
    val values = parts.drop(1).associate { it.substringBefore('=') to it.substringAfter('=', "") }
    val usual = PlaybackPreferences()
    fun flag(name: String, usual: Boolean) = values[name]?.toBooleanStrict() ?: usual
    return try {
        PlaybackPreferences(
            audioLanguages = values["audioLanguages"].toTexts(),
            subtitles =
                when (values["subtitles"]) {
                    ALWAYS ->
                        SubtitlePreference.Always(values["subtitleLanguages"].toTexts(), flag("prefersCaptions", usual = false))
                    FORCED -> SubtitlePreference.ForcedOnly
                    else -> usual.subtitles
                },
            prefersAudioDescription = flag("prefersAudioDescription", usual.prefersAudioDescription),
            maxHeight = values["maxHeight"]?.toInt(),
            maxHeightOnMetered = values["maxHeightOnMetered"]?.toInt(),
            maxBitrate = values["maxBitrate"]?.toLong(),
            allowsHdr = flag("allowsHdr", usual.allowsHdr),
            liveDistance = values["liveDistance"]?.let(Duration::parseIsoString),
            liveReplay = values["liveReplay"]?.let(Duration::parseIsoString) ?: usual.liveReplay,
            prefersSoftware = flag("prefersSoftware", usual.prefersSoftware),
            skipsFailedItems = flag("skipsFailedItems", usual.skipsFailedItems),
            matchesFrameRate = flag("matchesFrameRate", usual.matchesFrameRate),
        )
    } catch (_: IllegalArgumentException) {
        null // no number, no time, or a sign that nothing here writes
    }
}

private fun List<String>.toText(): String? = ifEmpty { null }?.joinToString(",") { URLEncoder.encode(it, "UTF-8") }

private fun String?.toTexts(): List<String> = this?.split(',')?.map { URLDecoder.decode(it, "UTF-8") }.orEmpty()
