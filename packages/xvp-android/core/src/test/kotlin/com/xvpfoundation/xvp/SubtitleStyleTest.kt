package com.xvpfoundation.xvp

import android.content.Context
import android.content.ContextWrapper
import android.graphics.Color
import android.graphics.Typeface
import android.view.accessibility.CaptioningManager
import android.view.accessibility.CaptioningManager.CaptionStyle
import kotlin.test.Test
import kotlin.test.assertEquals
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class SubtitleStyleTest {

    private val app: Context = RuntimeEnvironment.getApplication()
    private val settings = shadowOf(app.getSystemService(CaptioningManager::class.java))

    @Test
    fun whoHasNeverChosenGetsOurLook() {
        assertEquals(SubtitleStyle(), SubtitleStyle.system(app))
    }

    @Test
    fun theSizeCountsAlsoWhileCaptionsAreOff() {
        settings.setFontScale(1.5f)
        assertEquals(SubtitleStyle(scale = 1.5f), SubtitleStyle.system(app))
    }

    @Test
    fun whoWantsWhiteOnBlackGetsIt() {
        settings.setEnabled(true)
        val none = 0x000000FF // how Android writes that there is no color. It is blue that nobody can see
        assertEquals(SubtitleStyle(backgroundColor = Color.BLACK, windowColor = none), SubtitleStyle.system(app))
    }

    @Test
    fun aStyleOfOnesOwnIsTakenOver() {
        settings.setUserStyle(
            Color.YELLOW,
            Color.TRANSPARENT,
            CaptionStyle.EDGE_TYPE_DROP_SHADOW,
            Color.RED,
            Color.BLUE,
            "monospace",
        )
        val expected =
            SubtitleStyle(
                textColor = Color.YELLOW,
                backgroundColor = Color.TRANSPARENT,
                windowColor = Color.BLUE,
                edge = SubtitleEdge.DropShadow,
                edgeColor = Color.RED,
                typeface = Typeface.MONOSPACE,
            )
        assertEquals(expected, SubtitleStyle.system(app))
    }

    @Test
    fun aPreviewHasNoCaptionSettings() {
        val preview =
            object : ContextWrapper(app) {
                override fun getSystemService(name: String): Any? = null
            }
        assertEquals(SubtitleStyle(), SubtitleStyle.system(preview))
    }

    @Test
    fun aLogShowsColorsAsPeopleWriteThem() {
        assertEquals(
            "SubtitleStyle(scale=1.0, textColor=#ffffffff, backgroundColor=#bf000000, windowColor=#00000000, " +
                "edge=None, edgeColor=#ff000000, isDefaultTypeface=true)",
            SubtitleStyle().toString(),
        )
    }
}
