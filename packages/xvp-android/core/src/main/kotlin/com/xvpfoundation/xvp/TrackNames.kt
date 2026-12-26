package com.xvpfoundation.xvp

import android.content.Context
import android.icu.text.DisplayContext
import android.icu.text.LocaleDisplayNames
import java.util.Locale
import kotlin.math.roundToInt

/** Names tracks for a menu in the language of [context], see [Track.displayName]. */
internal class TrackNames(private val context: Context) {

    private val viewer = context.resources.configuration.locales[0]

    fun name(track: Track): String =
        when (track) {
            is Track.Video -> video(track)
            is Track.Audio -> audio(track)
            is Track.Subtitles -> subtitles(track)
        }

    /** Such as "4K Dolby Vision", "1080p60" or "Angle 2, 1080p". */
    private fun video(track: Track.Video): String {
        val label = track.label?.ifBlank { null }
        val rate = track.frameRate?.roundToInt()?.takeIf { it >= HIGH_RATE }?.toString().orEmpty()
        val quality = track.size?.let { usualName(it) + rate }
        val name =
            when {
                quality == null ->
                    label
                        ?: track.bitrate?.let { context.getString(R.string.xvp_track_bitrate, it / 1_000_000f) }
                        ?: context.getString(R.string.xvp_track_unknown_quality)
                // Most streams have no other name than the size, such as "1920x800".
                label == null || label.matches(SIZE) || label in quality -> quality
                quality in label -> label
                else -> list(label, quality)
            }
        val range =
            when (track.dynamicRange) {
                DynamicRange.Sdr -> ""
                DynamicRange.DolbyVision -> "Dolby Vision"
                else -> "HDR"
            }
        return if (range in name) name else "$name $range"
    }

    /** Such as "English, 5.1", "Deutsch (Audiodeskription)" or "Français, Commentaire du réalisateur". */
    private fun audio(track: Track.Audio): String {
        val sound =
            when (track.channels) {
                null -> null
                1 -> context.getString(R.string.xvp_track_mono)
                2 -> context.getString(R.string.xvp_track_stereo)
                6 -> "5.1"
                7 -> "6.1"
                8 -> "7.1"
                else -> context.getString(R.string.xvp_track_surround)
            }
        val description = Note(context.getString(R.string.xvp_track_description), DESCRIPTION).takeIf { track.isDescription }
        val made = made(track.isMachineGenerated, track.isTranslation)
        val name = special(name(track.language, track.label), listOfNotNull(description) + made)
        return when {
            name == null -> sound ?: context.getString(R.string.xvp_track_unknown_language)
            // Nearly all sound is mono or stereo, so that tells nothing apart. And some labels say the rest already.
            sound == null || track.channels in 1..2 || sound in name -> name
            else -> list(name, sound)
        }
    }

    /** Such as "Deutsch (erzwungen)" or "English (CC)". */
    private fun subtitles(track: Track.Subtitles): String {
        val kind =
            when {
                track.isForced -> Note(context.getString(R.string.xvp_track_forced), FORCED)
                track.isCaptions -> Note("CC", CAPTIONS)
                else -> null
            }
        val made = made(track.isMachineGenerated, track.isTranslation)
        return special(name(track.language, track.label), listOfNotNull(kind) + made)
            ?: context.getString(R.string.xvp_track_unknown_language)
    }

    /** Who made a track. */
    private fun made(isMachineGenerated: Boolean, isTranslation: Boolean): List<Note> =
        listOfNotNull(
            Note(context.getString(R.string.xvp_track_generated), GENERATED).takeIf { isMachineGenerated },
            Note(context.getString(R.string.xvp_track_translation), TRANSLATION).takeIf { isTranslation },
        )

    /** The language in the words of the viewer, and the label if that says more. Null if nobody knows either. */
    private fun name(tag: String?, text: String?): String? {
        val label = text?.ifBlank { null }
        val language = Locale.forLanguageTag(tag.orEmpty().replace('_', '-')).stripExtensions()
        if (language.language in NO_LANGUAGE) return label
        val name =
            LocaleDisplayNames.getInstance(
                    viewer,
                    DisplayContext.CAPITALIZATION_FOR_UI_LIST_OR_MENU,
                    DisplayContext.DIALECT_NAMES,
                )
                .localeDisplayName(language)
        if (label == null) return name
        // Most labels name the language as well: in the words of the viewer, in its own or in English.
        val readers = listOf(viewer, language, Locale.ENGLISH)
        val short = readers.map { language.getDisplayLanguage(it) }
        val long = readers.map { language.getDisplayName(it) }
        return when {
            (short + long + tag).any { label.equals(it, ignoreCase = true) } -> name
            short.any { label.contains(it, ignoreCase = true) } -> label
            else -> list(name, label)
        }
    }

    /** Something special about a track, and how its label may have said that already. */
    private class Note(val text: String, val inLabel: Regex)

    /** Adds the [notes] that the label does not have. Null if there is nothing to say at all. */
    private fun special(name: String?, notes: List<Note>): String? {
        val new = notes.filterNot { name != null && (it.text in name || it.inLabel in name) }
        if (new.isEmpty()) return name
        val language = name ?: context.getString(R.string.xvp_track_unknown_language)
        return "$language (${new.map { it.text }.reduce(::list)})"
    }

    private fun list(first: String, second: String): String = context.getString(R.string.xvp_track_list, first, second)

    /**
     * What people call a picture of this [size]. A film is often lower than the screen that it was made for, so 1920 by
     * 800 is "1080p" too. The screens of cinemas are a little wider than others.
     */
    private fun usualName(size: VideoSize): String {
        val lines = minOf(size.width, size.height)
        val screen = maxOf(size.width, size.height) * 9 / 16
        val usual =
            USUAL_LINES.find { screen > lines && screen / it.toFloat() in 0.98f..1.07f }
                ?: USUAL_LINES.find { lines / it.toFloat() in 0.98f..1.02f }
        return when (usual) {
            2160 -> "4K"
            4320 -> "8K"
            else -> "${usual ?: lines}p"
        }
    }

    private companion object {
        val USUAL_LINES = listOf(144, 240, 360, 480, 540, 576, 720, 1080, 1440, 2160, 4320)

        /** Fewer pictures per second than this are usual, and not worth a word. */
        const val HIGH_RATE = 40

        /** Not known, several, one without a code, and nobody speaks. */
        val NO_LANGUAGE = setOf("", "und", "mul", "mis", "zxx")

        val SIZE = Regex("""\d+ ?[x×] ?\d+""")
        val FORCED = Regex("forc|forz", RegexOption.IGNORE_CASE)
        val CAPTIONS = Regex("""\b(cc|sdh)\b|caption""", RegexOption.IGNORE_CASE)
        val DESCRIPTION = Regex("des[ck]ri", RegexOption.IGNORE_CASE)
        val GENERATED = Regex("""\bauto|generat|génér|\bai\b""", RegexOption.IGNORE_CASE)
        val TRANSLATION = Regex("transl|tradu|übersetz", RegexOption.IGNORE_CASE)
    }
}
