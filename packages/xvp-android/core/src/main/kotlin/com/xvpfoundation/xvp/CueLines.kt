package com.xvpfoundation.xvp

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Shader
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
import android.text.style.CharacterStyle
import android.text.style.MetricAffectingSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.UnderlineSpan
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

private class FilmStyle(private val style: CueStyle) : MetricAffectingSpan() {
    override fun updateMeasureState(paint: TextPaint) {
        style.typeface?.let { paint.typeface = it }
    }

    override fun updateDrawState(paint: TextPaint) {
        updateMeasureState(paint)
        if (paint.style == Paint.Style.FILL) style.color?.let { paint.color = it }
    }
}

/** A syllable is painted with the same layout as the rest of the line, including joined letters. */
private class Singing(private val part: EngineCue.Syllable, private val sweep: Shader?) : CharacterStyle() {
    override fun updateDrawState(paint: TextPaint) {
        if (paint.style != Paint.Style.FILL) {
            if (!part.outline) paint.color = Color.TRANSPARENT
        } else if (sweep == null) {
            paint.color = part.secondary
        } else {
            paint.color = Color.WHITE
            paint.shader = sweep
        }
    }
}

/** Text in lines, one below the other. Each paragraph runs in the direction of its own first letter. */
internal class CueLines(group: CueGroup, language: String?, look: CueLook, picture: CueBox, visible: CueBox) :
    CueText(group.cues, language, look) {

    private val paint = look.paint(language)
    private val videoHeight = picture.height * look.style.scale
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
        val text = joined(group.cues, look.followsFilm)
        layout = layOut(text, max((widest - 2 * look.padding).toInt(), 1))
        appearance?.let { karaoke(text, group.cues.first(), it.karaoke) }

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

    private fun karaoke(text: SpannableStringBuilder, cue: Cue, parts: List<EngineCue.Syllable>) {
        data class Piece(val start: Int, val end: Int, val left: Float, val width: Float)

        for (part in parts) {
            if (part.progress >= 1f || part.start !in text.indices || part.end !in part.start + 1..text.length) continue
            if (part.progress <= 0f) {
                text.setSpan(Singing(part, null), part.start, part.end, SPAN_EXCLUSIVE_EXCLUSIVE)
                continue
            }
            // A sweep can run over a line break. Its distance is the width of all its pieces together.
            val lines = layout.getLineForOffset(part.start)..layout.getLineForOffset(part.end - 1)
            val pieces = lines.map { line ->
                val start = max(part.start, layout.getLineStart(line))
                val end = min(part.end, layout.getLineEnd(line))
                val from = layout.getPrimaryHorizontal(start)
                val to =
                    when {
                        end < layout.getLineEnd(line) -> layout.getPrimaryHorizontal(end)
                        layout.getParagraphDirection(line) < 0 -> layout.getLineLeft(line)
                        else -> layout.getLineRight(line)
                    }
                Piece(start, end, min(from, to), abs(from - to))
            }
            var remaining = pieces.fold(0f) { sum, piece -> sum + piece.width } * part.progress
            for ((start, end, left, width) in pieces) {
                if (remaining < width) {
                    val primary = cue.styles.lastOrNull { it.start <= start && it.end > start && it.color != null }
                    val color = primary?.color ?: look.style.textColor
                    val x = left + remaining
                    val sweep =
                        if (remaining <= 0f) null
                        else LinearGradient(x - 0.5f, 0f, x + 0.5f, 0f, color, part.secondary, Shader.TileMode.CLAMP)
                    text.setSpan(Singing(part, sweep), start, end, SPAN_EXCLUSIVE_EXCLUSIVE)
                }
                remaining -= width
            }
        }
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
        val line = appearance
        if (line == null) {
            filled.color = look.style.backgroundColor
            if (Color.alpha(filled.color) > 0) canvas.drawPath(background, filled)
            drawWithEdge(paint) { layout.draw(canvas) }
            return
        }
        paint.strokeWidth = (line.outline?.size ?: 0f) * 2 * videoHeight
        paint.strokeJoin = Paint.Join.ROUND
        line.shadow?.takeIf { it.size > 0f }?.let {
            val distance = it.size * videoHeight
            paint.style = Paint.Style.FILL_AND_STROKE
            paint.color = it.color
            canvas.save()
            canvas.translate(distance, distance)
            layout.draw(canvas)
            canvas.restore()
        }
        line.outline?.takeIf { it.size > 0f }?.let {
            paint.style = Paint.Style.STROKE
            paint.color = it.color
            layout.draw(canvas)
        }
        paint.style = Paint.Style.FILL
        paint.color = look.style.textColor
        layout.draw(canvas)
    }

    private companion object {
        /** Of the video, for subtitles without a place. */
        const val USUAL_WIDTH = 0.9f

        /** One text for all cues, with a paragraph for each line that they have. */
        fun joined(cues: List<Cue>, followsFilm: Boolean): SpannableStringBuilder {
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
