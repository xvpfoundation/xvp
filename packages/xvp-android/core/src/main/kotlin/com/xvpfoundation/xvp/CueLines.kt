package com.xvpfoundation.xvp

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Typeface
import android.graphics.text.LineBreakConfig
import android.os.Build
import android.text.Layout
import android.text.SpannableStringBuilder
import android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextDirectionHeuristics.FIRSTSTRONG_LTR
import android.text.style.AlignmentSpan
import android.text.style.MetricAffectingSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.UnderlineSpan
import kotlin.math.max
import kotlin.math.min

private class FilmStyle(private val style: CueStyle) : MetricAffectingSpan() {
    override fun updateMeasureState(paint: TextPaint) {
        style.typeface?.let { paint.typeface = it }
    }

    override fun updateDrawState(paint: TextPaint) {
        updateMeasureState(paint)
        if (paint.style != Paint.Style.STROKE) style.color?.let { paint.color = it }
    }
}

/** Text in lines, one below the other. Each paragraph runs in the direction of its own first letter. */
internal class CueLines(group: CueGroup, language: String?, look: CueLook, picture: CueBox, visible: CueBox) :
    CueText(group.cues, language, look) {

    private val paint = look.paint(language)
    private val layout: StaticLayout
    private val background: Path

    /** Where [layout] lies in the box. */
    private val left: Float
    private val top: Float

    override val width: Float
    override val height: Float

    init {
        val fixedWidth = group.placement?.size?.let { min(it * picture.width, visible.width) }
        val widest = fixedWidth ?: (visible.width * if (group.placement == null) USUAL_WIDTH else 1f)
        layout = layOut(joined(group.cues, look.followsFilm), max((widest - 2 * look.padding).toInt(), 1))

        val lines = 0..<layout.lineCount
        val first = if (fixedWidth == null) lines.minOf(layout::getLineLeft) else 0f
        left = look.padding - first
        width = fixedWidth ?: (left + lines.maxOf(layout::getLineRight) + look.padding)

        val region = group.placement?.region
        height = if (region == null) layout.height.toFloat() else min(region.lines * look.line, visible.height)
        // A region fills from below. When it is full, old lines leave it at the top, or new ones are cut off.
        val isCut = layout.height > height && region?.scrollsUp == false
        top = if (isCut) 0f else height - layout.height
        val seen = lines.filter { layout.getLineTop(it) + top > -1 && layout.getLineBottom(it) + top < height + 1 }
        background =
            backgroundOf(
                seen.map {
                    val isEmpty = layout.getLineMax(it) == 0f
                    Strip(
                        left = layout.getLineLeft(it) - if (isEmpty) 0f else look.padding,
                        right = layout.getLineRight(it) + if (isEmpty) 0f else look.padding,
                        top = layout.getLineTop(it).toFloat(),
                        bottom = layout.getLineBottom(it).toFloat(),
                    )
                },
                look.corner,
            )
    }

    // Lint wants the same constant from `LineBreaker`, which came three years after our oldest Android.
    @Suppress("WrongConstant")
    private fun layOut(text: CharSequence, width: Int): StaticLayout =
        StaticLayout.Builder.obtain(text, 0, text.length, paint, width)
            .setTextDirection(FIRSTSTRONG_LTR)
            .setIncludePad(false)
            .setBreakStrategy(Layout.BREAK_STRATEGY_BALANCED) // lines of about the same length are easier to read
            .also {
                // Letters that the typeface does not have come from another one, which can be higher.
                if (Build.VERSION.SDK_INT >= 28) it.setUseLineSpacingFromFallbacks(true)
                // Japanese has no spaces. This breaks a line between two phrases, not in the middle of a word.
                if (Build.VERSION.SDK_INT >= 33) {
                    val phrases = LineBreakConfig.LINE_BREAK_WORD_STYLE_PHRASE
                    it.setLineBreakConfig(LineBreakConfig.Builder().setLineBreakWordStyle(phrases).build())
                }
            }
            .build()

    override fun drawText(canvas: Canvas, filled: Paint) {
        if (layout.height > height) canvas.clipRect(0f, 0f, width, height)
        canvas.translate(left, top)
        filled.color = look.style.backgroundColor
        if (Color.alpha(filled.color) > 0) canvas.drawPath(background, filled)
        drawWithEdge(paint) { layout.draw(canvas) }
    }

    private companion object {
        /** Of the video, for subtitles without a place. */
        const val USUAL_WIDTH = 0.9f

        /** One text for all cues, with a paragraph for each line that they have. */
        fun joined(cues: List<Cue>, followsFilm: Boolean): CharSequence {
            val all = SpannableStringBuilder()
            for (cue in cues) {
                if (all.isNotEmpty()) all.append('\n')
                val start = all.length
                all.append(cue.text)
                for (style in cue.styles) {
                    val from = (start + style.start).coerceIn(start, all.length)
                    val to = (start + style.end).coerceIn(from, all.length)
                    fun mark(what: Any) = all.setSpan(what, from, to, SPAN_EXCLUSIVE_EXCLUSIVE)
                    if (from == to) continue
                    if (followsFilm && (style.typeface != null || style.color != null)) mark(FilmStyle(style))
                    if (style.isBold) mark(StyleSpan(Typeface.BOLD))
                    if (style.isItalic) mark(StyleSpan(Typeface.ITALIC))
                    if (style.isUnderlined) mark(UnderlineSpan())
                    if (style.isStruckThrough) mark(StrikethroughSpan())
                }
                align(all, start, cue.placement?.alignment ?: 0.5f)
            }
            return all
        }

        /** Android aligns in the direction of the text. Our [alignment] goes from left to right in every language. */
        private fun align(text: SpannableStringBuilder, start: Int, alignment: Float) {
            var from = start
            while (from < text.length) {
                val end = text.indexOf('\n', from)
                val to = if (end < 0) text.length else end + 1
                val isRightToLeft = FIRSTSTRONG_LTR.isRtl(text, from, to - from)
                val side =
                    when {
                        alignment in 0.25f..0.75f -> Layout.Alignment.ALIGN_CENTER
                        (alignment < 0.5f) != isRightToLeft -> Layout.Alignment.ALIGN_NORMAL
                        else -> Layout.Alignment.ALIGN_OPPOSITE
                    }
                text.setSpan(AlignmentSpan.Standard(side), from, to, SPAN_EXCLUSIVE_EXCLUSIVE)
                from = to
            }
        }
    }
}
