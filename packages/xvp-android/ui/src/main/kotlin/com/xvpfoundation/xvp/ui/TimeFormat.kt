@file:JvmName("TimeFormatKt")

package com.xvpfoundation.xvp.ui

import android.content.Context
import android.icu.text.MeasureFormat
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalConfiguration
import java.util.Locale
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/**
 * A time as [PlayerControls] writes it, for the start of a chapter or the length of a film: 0:12, 4:05 or 1:02:03.
 *
 * For the place where playback is, [TimelineState.timeText] knows more, for example that a live stream counts back from
 * now.
 *
 * @param context has the language of your texts, and with it the digits. It is also what `Track.displayName` takes
 */
public fun formatPlaybackTime(context: Context, time: Duration): String =
    time.asClock(context.resources.configuration.locales[0])

/** The language of the app, for digits and units. */
@Composable internal fun currentLocale(): Locale = LocalConfiguration.current.locales[0]

/** For the eye: 4:05 or 1:02:03. `DateUtils.formatElapsedTime` writes 04:05, and nothing in a preview. */
internal fun Duration.asClock(locale: Locale): String {
    if (isInfinite()) return "\u221E"
    val whole = inWholeSeconds.seconds // or half a second before zero would be minus zero
    return whole.absoluteValue.toComponents { hours, minutes, seconds, _ ->
        val time =
            if (hours > 0) String.format(locale, "%d:%02d:%02d", hours, minutes, seconds)
            else String.format(locale, "%d:%02d", minutes, seconds)
        if (whole.isNegative()) "\u2212$time" else time
    }
}

/** For the ear: 1 hour, 2 minutes, 3 seconds. */
internal fun Duration.asWords(locale: Locale): String = toComponents { hours, minutes, seconds, _ ->
    val parts =
        listOfNotNull(
            Measure(hours, MeasureUnit.HOUR).takeIf { hours != 0L },
            Measure(minutes, MeasureUnit.MINUTE).takeIf { minutes != 0 },
            Measure(seconds, MeasureUnit.SECOND).takeIf { seconds != 0 || inWholeMinutes == 0L },
        )
    MeasureFormat.getInstance(locale, MeasureFormat.FormatWidth.WIDE).formatMeasures(*parts.toTypedArray())
}
