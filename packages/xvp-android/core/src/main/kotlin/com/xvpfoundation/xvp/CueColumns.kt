package com.xvpfoundation.xvp

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Typeface
import android.icu.lang.UCharacter
import android.icu.lang.UProperty
import android.icu.text.BreakIterator
import java.util.Locale
import kotlin.math.min

/**
 * Text in columns, from top to bottom. Letters of Chinese, Japanese and Korean stand upright, all others lie on their
 * side, as in a book.
 */
internal class CueColumns(group: CueGroup, language: String?, look: CueLook, picture: CueBox, visible: CueBox) :
    CueText(group.cues, language, look) {

    /** One upright letter, or a word that lies on its side. */
    private class Piece(
        val text: String,
        val isUpright: Boolean,
        val style: CueStyle?,
        val typeface: Typeface,
        val length: Float,
    ) {
        /** The middle of the column, and where the piece begins. */
        var x = 0f
        var y = 0f
    }

    private val paint = look.paint(language)
    private val pieces: List<Piece>
    private val background: Path

    override val width: Float
    override val height: Float

    init {
        val fixedHeight = group.placement?.size?.let { min(it * picture.height, visible.height) }
        val longest = (fixedHeight ?: (visible.height * USUAL_HEIGHT)) - 2 * look.padding
        val columns = group.cues.flatMap { columnsOf(it, longest) }
        val lengths = columns.map { column -> column.fold(0f) { sum, piece -> sum + piece.length } }
        width = columns.size * look.line
        height = fixedHeight ?: (lengths.max() + 2 * look.padding)

        val strips = columns.mapIndexed { index, column ->
            // The next column is on the left in Japanese, and on the right in Mongolian.
            val place = if (group.direction == CueDirection.VerticalLeft) columns.lastIndex - index else index
            val alignment = group.placement?.alignment ?: 0.5f
            val top = look.padding + (height - 2 * look.padding - lengths[index]) * alignment
            var y = top
            for (piece in column) {
                piece.x = (place + 0.5f) * look.line
                piece.y = y
                y += piece.length
            }
            val edge = if (column.isEmpty()) 0f else look.padding
            Strip(top - edge, y + edge, place * look.line, (place + 1) * look.line)
        }
        pieces = columns.flatten()
        background = backgroundOf(strips.sortedBy { it.top }, look.corner)
        // The shape was made for lines. Columns are the same with x and y swapped.
        background.transform(Matrix().apply { setValues(floatArrayOf(0f, 1f, 0f, 1f, 0f, 0f, 0f, 0f, 1f)) })
    }

    override fun drawText(canvas: Canvas, filled: Paint) {
        filled.color = look.style.backgroundColor
        if (Color.alpha(filled.color) > 0) canvas.drawPath(background, filled)
        drawWithEdge(paint) { for (index in pieces.indices) draw(pieces[index], canvas) }
    }

    private fun draw(piece: Piece, canvas: Canvas) {
        paint.typeface = piece.typeface
        if (look.followsFilm && paint.style != Paint.Style.STROKE) {
            paint.color = piece.style?.color ?: look.style.textColor
        }
        if (piece.isUpright) {
            paint.textAlign = Paint.Align.CENTER
            paint.fontFeatureSettings = VERTICAL
            canvas.drawText(piece.text, piece.x, piece.y + (0.5f + UPRIGHT_MIDDLE) * look.textSize, paint)
        } else {
            paint.textAlign = Paint.Align.LEFT
            paint.fontFeatureSettings = null
            canvas.save()
            canvas.translate(piece.x, piece.y)
            canvas.rotate(90f)
            canvas.drawText(piece.text, 0f, LYING_MIDDLE * look.textSize, paint)
            canvas.restore()
        }
        // The left side of a column is the lower side of the letters that lie in it.
        if (piece.style?.isUnderlined == true) drawLine(piece, piece.x - look.textSize / 2, canvas)
        if (piece.style?.isStruckThrough == true) drawLine(piece, piece.x, canvas)
    }

    private fun drawLine(piece: Piece, x: Float, canvas: Canvas) {
        val half = look.textSize * LINE / 2
        canvas.drawRect(x - half, piece.y, x + half, piece.y + piece.length, paint)
    }

    /** The columns of a cue: one for each of its lines, and more if one is longer than [longest]. */
    private fun columnsOf(cue: Cue, longest: Float): List<List<Piece>> {
        val columns = mutableListOf<List<Piece>>()
        var start = 0
        for (line in cue.text.split('\n')) {
            var column = mutableListOf<Piece>()
            var length = 0f
            // It knows which signs must not begin a column, such as a full stop.
            forEachPart(line, BreakIterator.getLineInstance(paint.textLocale)) { from, to ->
                val pieces = piecesOf(cue, start + from, start + to)
                val more = pieces.fold(0f) { sum, piece -> sum + piece.length }
                if (length + more > longest && column.isNotEmpty()) {
                    columns += column
                    column = mutableListOf()
                    length = 0f
                }
                column += pieces
                length += more
            }
            columns += column
            start += line.length + 1
        }
        return columns
    }

    private fun piecesOf(cue: Cue, start: Int, end: Int): List<Piece> {
        val pieces = mutableListOf<Piece>()
        var lyingFrom = start
        fun lie(to: Int) {
            if (lyingFrom < to) pieces += piece(cue, lyingFrom, to, isUpright = false)
        }
        forEachPart(cue.text.substring(start, end), BreakIterator.getCharacterInstance(Locale.ROOT)) { from, to ->
            val at = start + from
            if (cue.styles.any { it.start == at || it.end == at }) {
                lie(at)
                lyingFrom = at
            }
            if (standsUpright(cue.text.codePointAt(at))) {
                lie(start + from)
                pieces += piece(cue, start + from, start + to, isUpright = true)
                lyingFrom = start + to
            }
        }
        lie(end)
        return pieces
    }

    private fun piece(cue: Cue, start: Int, end: Int, isUpright: Boolean): Piece {
        val text = cue.text.substring(start, end)
        val style = cue.styles.find { start in it.start..<it.end }
        val face = style?.typeface?.takeIf { look.followsFilm } ?: look.style.typeface
        val typeface =
            when {
                style?.isBold == true && style.isItalic -> Typeface.create(face, Typeface.BOLD_ITALIC)
                style?.isBold == true -> Typeface.create(face, Typeface.BOLD)
                style?.isItalic == true -> Typeface.create(face, Typeface.ITALIC)
                else -> face
            }
        paint.typeface = typeface
        return Piece(text, isUpright, style, typeface, if (isUpright) look.textSize else paint.measureText(text))
    }

    private companion object {
        /** Of the video, for text without a size. */
        const val USUAL_HEIGHT = 0.9f

        /** Signs such as brackets and the long vowel of Japanese have another form in columns. */
        const val VERTICAL = "'vert'"

        /** How high above the baseline the middle of a letter is, in sizes of the text. */
        const val UPRIGHT_MIDDLE = 0.38f
        const val LYING_MIDDLE = 0.35f

        /** How thick a line under letters is, as in text of Android. */
        const val LINE = 1 / 18f

        fun standsUpright(letter: Int): Boolean =
            when (UCharacter.getIntPropertyValue(letter, UProperty.EAST_ASIAN_WIDTH)) {
                UCharacter.EastAsianWidth.WIDE,
                UCharacter.EastAsianWidth.FULLWIDTH -> true
                else -> false
            }

        inline fun forEachPart(text: String, breaks: BreakIterator, action: (from: Int, to: Int) -> Unit) {
            breaks.setText(text)
            var from = breaks.first()
            var to = breaks.next()
            while (to != BreakIterator.DONE) {
                action(from, to)
                from = to
                to = breaks.next()
            }
        }
    }
}
