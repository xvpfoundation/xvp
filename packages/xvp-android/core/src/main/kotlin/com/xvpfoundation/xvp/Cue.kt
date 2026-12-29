package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.RectF
import android.graphics.Typeface
import androidx.annotation.ColorInt
import androidx.compose.runtime.Immutable
import java.util.Objects
import kotlin.time.Duration

/** A subtitle, for an app that draws them itself. */
@Immutable
public class Cue
internal constructor(
    /** With line breaks. Empty if [image] is there. */
    public val text: String,
    /** When it appears, as a time of the media. [PlayerState.subtitleDelay] is not in it. */
    public val start: Duration,
    /** When it goes, as a time of the media. */
    public val end: Duration,
    styles: List<CueStyle>,
    /** Where it wants to be. Null for the usual place at the bottom. */
    public val placement: CuePlacement?,
    private val appImage: Bitmap?,
    /** Whether it belongs to [Tracks.secondSubtitles]. */
    public val isSecond: Boolean,
    /** What the engine has in place of an image. It is a lot smaller. */
    internal val picture: CuePicture?,
    internal val appearance: EngineCue.Appearance?,
) {
    public constructor(
        text: String,
        start: Duration,
        end: Duration,
        styles: List<CueStyle> = emptyList(),
        placement: CuePlacement? = null,
        image: Bitmap? = null,
        isSecond: Boolean = false,
    ) : this(text, start, end, styles, placement, image, isSecond, picture = null, appearance = null)

    /** For subtitles that are pictures, such as those of a disc. It covers the whole video. */
    public val image: Bitmap?
        get() = appImage ?: picture?.whole

    /**
     * What there is to see of [image], without the empty rest, and where that lies: in parts of the video, from 0 to 1.
     * Null if there is only the [image]. For the adapter of Media3.
     */
    @InternalXvpApi
    public val visibleImage: Pair<Bitmap, RectF>?
        get() = picture?.run { bitmap to on(RectF(0f, 0f, 1f, 1f)) }

    /** How parts of [text] look. All the rest looks as usual. */
    public val styles: List<CueStyle> = styles.frozen()

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is Cue &&
                text == other.text &&
                start == other.start &&
                end == other.end &&
                styles == other.styles &&
                placement == other.placement &&
                appImage == other.appImage &&
                isSecond == other.isSecond &&
                picture == other.picture &&
                appearance == other.appearance

    override fun hashCode(): Int = Objects.hash(text, start, end, styles, placement, appImage, isSecond, picture, appearance)

    override fun toString(): String =
        "Cue(text=$text, start=$start, end=$end, styles=$styles, placement=$placement, " +
            "image=${(appImage ?: picture?.bitmap)?.run { "${width}x$height" }}, isSecond=$isSecond)"
}

/** How a part of [Cue.text] looks, from the letter at [start] up to the one before [end]. */
@Immutable
@OptIn(ExperimentalVersionOverloading::class)
public class CueStyle(
    /** The first letter, as an index in [Cue.text]. */
    public val start: Int,
    /** The index behind the last letter. */
    public val end: Int,
    /** Whether the letters are thicker. */
    public val isBold: Boolean = false,
    /** Whether the letters are slanted. */
    public val isItalic: Boolean = false,
    /** Whether there is a line below the letters. */
    public val isUnderlined: Boolean = false,
    /** Whether there is a line through the letters. */
    public val isStruckThrough: Boolean = false,
    /** Color of the letters as ARGB. Null for the viewer's usual color. */
    @param:IntroducedAt("1") @get:ColorInt public val color: Int? = null,
    /** The font that came with the film. Null unless [Media.embeddedFonts] is on and the font could be loaded. */
    @param:IntroducedAt("1") public val typeface: Typeface? = null,
) {
    override fun equals(other: Any?): Boolean =
        this === other ||
            other is CueStyle &&
                start == other.start &&
                end == other.end &&
                isBold == other.isBold &&
                isItalic == other.isItalic &&
                isUnderlined == other.isUnderlined &&
                isStruckThrough == other.isStruckThrough &&
                color == other.color &&
                typeface == other.typeface

    override fun hashCode(): Int =
        Objects.hash(start, end, isBold, isItalic, isUnderlined, isStruckThrough, color, typeface)

    override fun toString(): String =
        "CueStyle(start=$start, end=$end, isBold=$isBold, isItalic=$isItalic, isUnderlined=$isUnderlined, " +
            "isStruckThrough=$isStruckThrough, color=$color, typeface=$typeface)"
}

/** Where the box of a cue lies. Numbers are parts of the video, from 0 to 1. Out of range becomes the nearest one. */
@Immutable
public class CuePlacement
internal constructor(
    x: Float,
    y: Float,
    anchorX: Float,
    anchorY: Float,
    /** A line of text to be on, in place of [y]: 0 for the first, -1 for the last. */
    public val line: Int?,
    size: Float?,
    alignment: Float,
    /** Which way the text runs. [CueDirection.Horizontal] by default. */
    public val direction: CueDirection,
    /** A box of a fixed height that several cues share. An app sees them all at the same place. */
    internal val region: EngineCue.Region?,
) {
    public constructor(
        x: Float = 0.5f,
        y: Float = 1f,
        anchorX: Float = 0.5f,
        anchorY: Float = 1f,
        line: Int? = null,
        size: Float? = null,
        alignment: Float = 0.5f,
        direction: CueDirection = CueDirection.Horizontal,
    ) : this(x, y, anchorX, anchorY, line, size, alignment, direction, region = null)

    /** From 0 at the left to 1. */
    public val x: Float = x.part("x")

    /** From 0 at the top to 1. */
    public val y: Float = y.part("y")

    /** Which point of the box lies on [x]: 0 its left side, 1 its right side. */
    public val anchorX: Float = anchorX.part("anchorX")

    /** Which point of the box lies on [y]: 0 its top, 1 its bottom. */
    public val anchorY: Float = anchorY.part("anchorY")

    /** How wide the box is, or how high if the text runs down. Null for as large as the text. */
    public val size: Float? = size?.part("size")

    /** Where lines begin in the box: 0 left, 0.5 in the middle, 1 right. */
    public val alignment: Float = alignment.part("alignment")

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is CuePlacement &&
                x == other.x &&
                y == other.y &&
                anchorX == other.anchorX &&
                anchorY == other.anchorY &&
                line == other.line &&
                size == other.size &&
                alignment == other.alignment &&
                direction == other.direction &&
                region == other.region

    override fun hashCode(): Int = Objects.hash(x, y, anchorX, anchorY, line, size, alignment, direction, region)

    override fun toString(): String =
        "CuePlacement(x=$x, y=$y, anchorX=$anchorX, anchorY=$anchorY, line=$line, size=$size, " +
            "alignment=$alignment, direction=$direction, region=$region)"
}

/** Which way the text runs. */
public enum class CueDirection {
    /** In lines, one below the other. */
    Horizontal,

    /** From top to bottom, the next line to the left, as in Japanese. */
    VerticalLeft,

    /** From top to bottom, the next line to the right, as in Mongolian. */
    VerticalRight,
}
