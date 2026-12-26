package com.xvpfoundation.xvp

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.view.accessibility.CaptioningManager
import android.view.accessibility.CaptioningManager.CaptionStyle
import androidx.annotation.ColorInt
import androidx.compose.runtime.Immutable
import java.util.Objects

/** How subtitles look. Colors are ARGB, as in `android.graphics.Color`. */
@Immutable
public class SubtitleStyle(
    scale: Float = 1f,
    /** The color of the letters. */
    @get:ColorInt public val textColor: Int = Color.WHITE,
    /** Behind each line. */
    @get:ColorInt public val backgroundColor: Int = 0xBF000000.toInt(),
    /** Behind the whole box. */
    @get:ColorInt public val windowColor: Int = Color.TRANSPARENT,
    /** What is around the letters, so that they stand out from the picture. */
    public val edge: SubtitleEdge = SubtitleEdge.None,
    /** The color of the [edge]. It does nothing with [SubtitleEdge.None]. */
    @get:ColorInt public val edgeColor: Int = Color.BLACK,
    /** The font of the letters. */
    public val typeface: Typeface = Typeface.DEFAULT,
) {
    /** How large the text is. 1 is a line of 1/18 of the height of the video, and a little more in a small one. */
    public val scale: Float = scale.checked("scale")

    /** The same with some things changed. */
    public fun copy(
        scale: Float = this.scale,
        textColor: Int = this.textColor,
        backgroundColor: Int = this.backgroundColor,
        windowColor: Int = this.windowColor,
        edge: SubtitleEdge = this.edge,
        edgeColor: Int = this.edgeColor,
        typeface: Typeface = this.typeface,
    ): SubtitleStyle =
        SubtitleStyle(
            scale = scale,
            textColor = textColor,
            backgroundColor = backgroundColor,
            windowColor = windowColor,
            edge = edge,
            edgeColor = edgeColor,
            typeface = typeface,
        )

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is SubtitleStyle &&
                scale == other.scale &&
                textColor == other.textColor &&
                backgroundColor == other.backgroundColor &&
                windowColor == other.windowColor &&
                edge == other.edge &&
                edgeColor == other.edgeColor &&
                typeface == other.typeface

    override fun hashCode(): Int =
        Objects.hash(scale, textColor, backgroundColor, windowColor, edge, edgeColor, typeface)

    override fun toString(): String =
        "SubtitleStyle(scale=$scale, textColor=${hex(textColor)}, backgroundColor=${hex(backgroundColor)}, " +
            "windowColor=${hex(windowColor)}, edge=$edge, edgeColor=${hex(edgeColor)}, " +
            "isDefaultTypeface=${typeface == Typeface.DEFAULT})"

    public companion object {

        /** What the viewer chose in the caption settings of the device. */
        public fun system(context: Context): SubtitleStyle {
            val usual = SubtitleStyle()
            val settings = context.getSystemService(CaptioningManager::class.java) ?: return usual // as in a preview
            val style = settings.userStyle
            // Android names white on solid black for a viewer who has never chosen. Ours hides less of the picture.
            val isChosen =
                settings.isEnabled || style.foregroundColor != Color.WHITE || style.backgroundColor != Color.BLACK
            if (!isChosen) return usual.copy(scale = settings.fontScale)
            return SubtitleStyle(
                scale = settings.fontScale,
                textColor = if (style.hasForegroundColor()) style.foregroundColor else usual.textColor,
                backgroundColor = if (style.hasBackgroundColor()) style.backgroundColor else usual.backgroundColor,
                windowColor = if (style.hasWindowColor()) style.windowColor else usual.windowColor,
                edge =
                    when (style.edgeType) {
                        CaptionStyle.EDGE_TYPE_OUTLINE -> SubtitleEdge.Outline
                        CaptionStyle.EDGE_TYPE_DROP_SHADOW -> SubtitleEdge.DropShadow
                        CaptionStyle.EDGE_TYPE_RAISED -> SubtitleEdge.Raised
                        CaptionStyle.EDGE_TYPE_DEPRESSED -> SubtitleEdge.Depressed
                        else -> SubtitleEdge.None
                    },
                edgeColor = if (style.hasEdgeColor()) style.edgeColor else usual.edgeColor,
                typeface = style.typeface ?: usual.typeface,
            )
        }

        private fun hex(@ColorInt color: Int): String = "#" + color.toHexString()
    }
}

/** The line around each letter. The list is that of the caption settings of Android. */
public enum class SubtitleEdge {
    /** Nothing but the letters. */
    None,
    /** A line all around the letters. */
    Outline,
    /** A soft shadow behind the letters. */
    DropShadow,

    /** As if the letters stood out of the picture. */
    Raised,

    /** As if the letters were pressed into the picture. */
    Depressed,
}

/** How a video fills a place of another shape. */
public enum class VideoFit {
    /** All of the video, with bars. */
    Fit,

    /** All of the place. The edges of the video are cut off. */
    Crop,

    /** All of both. The video gets another shape. */
    Stretch,
}

/** What the pictures are drawn on. */
public enum class SurfaceType {
    /** Exact, sharp and cheap, and shows HDR. */
    Surface,

    /** A part of the UI that can fade and turn. It costs more battery, and shows no HDR. */
    Texture,
}
