package com.xvpfoundation.xvp

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.text.TextPaint
import java.util.Locale
import kotlin.math.max

/**
 * A [SubtitleStyle] for one size of the video.
 *
 * @property line how high a line is, in pixels. All other sizes follow from it
 */
internal data class CueLook(val style: SubtitleStyle, val line: Float) {

    /** The caption settings of the viewer take precedence over a film's colors and fonts. */
    val followsFilm = style == SubtitleStyle(scale = style.scale)

    val textSize: Float = run {
        val sample = TextPaint()
        sample.typeface = style.typeface
        sample.textSize = 100f
        sample.fontMetrics.run { 100 * line / (descent - ascent) }
    }

    /** What stays free before and after the letters of a line. */
    val padding: Float = textSize * 0.3f

    /** Of the background. */
    val corner: Float = line * 0.18f

    /** How wide the edge around each letter is. */
    val edge: Float = max(textSize * 0.06f, 1f)

    /** @param language of the text. Some letters look different in Japanese and in Chinese */
    fun paint(language: String?): TextPaint {
        val paint = TextPaint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
        paint.typeface = style.typeface
        paint.textSize = textSize
        if (language != null) paint.textLocale = Locale.forLanguageTag(language)
        return paint
    }
}

/** The text of one box, measured and ready to draw. */
internal abstract class CueText(
    private val cues: List<Cue>,
    private val language: String?,
    protected val look: CueLook,
) {
    abstract val width: Float
    abstract val height: Float

    protected val appearance = cues.first().appearance?.takeIf { look.followsFilm }

    val opacity: Float = appearance?.opacity ?: 1f

    /** Draws at the origin of [canvas], and makes no object. [filled] is a paint for the background. */
    fun draw(canvas: Canvas, filled: Paint) {
        appearance?.let { line ->
            val anchor = cues.first().placement
            val x = width * (anchor?.anchorX ?: 0.5f)
            val y = height * (anchor?.anchorY ?: 1f)
            canvas.rotate(-line.rotation, x, y)
            canvas.scale(line.scaleX, line.scaleY, x, y)
        }
        val window = look.style.windowColor
        if (Color.alpha(window) > 0) {
            filled.color = window
            val corner = look.corner
            canvas.drawRoundRect(-corner, -corner, width + corner, height + corner, corner, corner, filled)
        }
        drawText(canvas, filled)
    }

    protected abstract fun drawText(canvas: Canvas, filled: Paint)

    /** Whether this would come out again, so that nobody has to measure it twice. */
    fun shows(cues: List<Cue>, language: String?, look: CueLook): Boolean =
        this.cues == cues && this.language == language && this.look == look

    /** Draws [letters] as often as their edge needs it. */
    protected inline fun drawWithEdge(paint: TextPaint, letters: () -> Unit) {
        val style = look.style
        val edge = look.edge
        when (style.edge) {
            SubtitleEdge.None -> Unit
            SubtitleEdge.Outline -> {
                paint.style = Paint.Style.STROKE
                paint.strokeJoin = Paint.Join.ROUND
                paint.strokeWidth = edge * 2 // one half lies under the letters
                paint.color = style.edgeColor
                letters()
                paint.style = Paint.Style.FILL
            }
            SubtitleEdge.DropShadow -> paint.setShadowLayer(edge, edge, edge, style.edgeColor)
            SubtitleEdge.Raised,
            SubtitleEdge.Depressed -> {
                // The light comes from the upper left.
                val isRaised = style.edge == SubtitleEdge.Raised
                paint.color = style.textColor
                paint.setShadowLayer(edge, -edge / 2, -edge / 2, if (isRaised) Color.WHITE else style.edgeColor)
                letters()
                paint.setShadowLayer(edge, edge / 2, edge / 2, if (isRaised) style.edgeColor else Color.WHITE)
            }
        }
        paint.color = style.textColor
        letters()
        paint.clearShadowLayer()
    }

    companion object {
        /** @param picture where the whole video lies, and [visible] what one can see of it */
        fun of(group: CueGroup, language: String?, look: CueLook, picture: CueBox, visible: CueBox): CueText =
            if (group.direction == CueDirection.Horizontal) CueLines(group, language, look, picture, visible)
            else CueColumns(group, language, look, picture, visible)
    }
}
