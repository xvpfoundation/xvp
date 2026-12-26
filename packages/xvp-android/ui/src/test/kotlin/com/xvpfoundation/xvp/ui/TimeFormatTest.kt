package com.xvpfoundation.xvp.ui

import android.content.Context
import android.content.res.Configuration
import androidx.test.core.app.ApplicationProvider
import java.util.Locale
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Duration
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class TimeFormatTest {
    private val arabic = Locale.forLanguageTag("ar-EG")

    @Test
    fun aClockShowsHoursOnlyIfThereAreSome() {
        assertEquals("0:00", Duration.ZERO.asClock(Locale.US))
        assertEquals("4:05", (4.minutes + 5.seconds + 999.milliseconds).asClock(Locale.US))
        assertEquals("59:59", (1.hours - 1.seconds).asClock(Locale.US))
        assertEquals("1:02:03", (1.hours + 2.minutes + 3.seconds).asClock(Locale.US))
        assertEquals("27:00:00", 27.hours.asClock(Locale.US))
    }

    @Test
    fun aClockHasAMinusAndNoHyphen() {
        assertEquals("\u22121:30", (-90).seconds.asClock(Locale.US))
    }

    @Test
    fun aClockHasTheDigitsOfTheViewer() {
        assertEquals("٤:٠٥", (4.minutes + 5.seconds).asClock(arabic))
    }

    @Test
    fun aMomentBeforeZeroIsNotMinusZero() {
        assertEquals("0:00", (-500).milliseconds.asClock(Locale.US))
        assertEquals("\u22120:01", (-1500).milliseconds.asClock(Locale.US))
    }

    @Test
    fun whatHasNoEndSaysSo() {
        assertEquals("\u221E", Duration.INFINITE.asClock(Locale.US))
    }

    @Test
    fun anAppWritesTimesAsTheControlsDo() {
        val app: Context = ApplicationProvider.getApplicationContext()
        fun of(language: String) =
            app.createConfigurationContext(Configuration().apply { setLocale(Locale.forLanguageTag(language)) })
        assertEquals("0:12", formatPlaybackTime(of("en"), 12.seconds + 900.milliseconds))
        assertEquals("٠:١٢", formatPlaybackTime(of("ar-EG"), 12.seconds))
    }

    @Test
    fun aScreenReaderSaysWords() {
        assertEquals("1 hour, 2 minutes, 3 seconds", (1.hours + 2.minutes + 3.seconds).asWords(Locale.US))
        assertEquals("3 minutes", 3.minutes.asWords(Locale.US))
        assertEquals("0 seconds", Duration.ZERO.asWords(Locale.US))
        assertEquals("3 Minuten, 20 Sekunden", 200.seconds.asWords(Locale.GERMANY).replace(" und", ","))
        assertEquals("-1 minute, -30 seconds", (-90).seconds.asWords(Locale.US))
    }
}
