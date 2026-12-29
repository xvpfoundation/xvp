package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import kotlin.math.max
import kotlin.math.min
import kotlin.math.round

/**
 * Draws cues over a video, for [XvpVideoView] and for the UI in Compose. Each place on the screen has a painter of its
 * own, and uses it on one thread.
 *
 * [layOut] does all the work, once for each change. [draw] makes no object, so it can run for every picture.
 */
@InternalXvpApi
public class SubtitlePainter {

    /**
     * A text on its way from one place to another.
     *
     * @property home where it is without controls
     * @property fromStrength how much one saw of it at [from]. 0 is nothing
     * @property toStrength 0 if the controls leave no room for it. Then it waits until they go
     */
    private class Block(
        val text: CueText,
        val isSecond: Boolean,
        val home: CueBox,
        val from: CueBox,
        val to: CueBox,
        val fromStrength: Float,
        val toStrength: Float,
    ) {
        val hasToMove: Boolean
            get() = from != to || fromStrength != toStrength

        fun left(moved: Float): Float = from.left + (to.left - from.left) * moved

        fun top(moved: Float): Float = from.top + (to.top - from.top) * moved

        fun strength(moved: Float): Float = fromStrength + (toStrength - fromStrength) * moved
    }

    /** A subtitle that is a picture. It stays on the video, whatever the controls do. */
    private class Image(val bitmap: Bitmap, val place: RectF)

    private var blocks = emptyList<Block>()
    private var images = emptyList<Image>()
    private var visible = CueBox(0f, 0f, 0f, 0f)
    private var moved = 1f
    private val filled = Paint(Paint.ANTI_ALIAS_FLAG)
    private val smooth = Paint(Paint.FILTER_BITMAP_FLAG)

    /**
     * Prepares what [draw] needs. All places are in pixels of the view.
     *
     * @param tracks say the languages of the text, because some letters look different in Japanese and in Chinese
     * @param picture where the whole video is. A part of it can lie outside of the view
     * @param width of the view, and [height] with it
     * @param controls what lies on top. Text makes room for it, and is not drawn if there is no room
     * @param density pixels for each dp
     * @return whether text has to move, because controls came or went. Then let the second parameter of [draw] go from
     *   0 to 1. New text is at its place at once
     */
    @IgnorableReturnValue
    public fun layOut(
        cues: List<Cue>,
        tracks: Tracks,
        style: SubtitleStyle,
        picture: RectF,
        width: Float,
        height: Float,
        controls: List<RectF>,
        density: Float,
    ): Boolean {
        val whole = picture.run { CueBox(left, top, width(), height()) }
        val visible = whole.intersect(CueBox(0f, 0f, width, height))
        images = cues.mapNotNull { it.imageOn(picture, visible) }
        // While the picture itself moves or grows, nothing can stay where it was.
        val before = if (visible == this.visible) blocks else emptyList()
        this.visible = visible
        if (visible.isEmpty) {
            blocks = emptyList()
            return false
        }

        val line = lineHeight(visible, density) * style.scale
        val first = CueLook(style, line)
        val second = CueLook(style, line * SECOND_SIZE)
        val margin = line * MARGIN
        val covered = controls.map {
            CueBox(it.left - margin, it.top - margin, it.width() + 2 * margin, it.height() + 2 * margin)
        }
        val homes = mutableListOf<CueBox>()
        val occupied = covered.toMutableList()
        // A disc subtitle or a TTML image can be in the other language's usual place.
        for (image in images) occupied += image.place.run { CueBox(left, top, width(), height()) }
        blocks =
            CueGroup.of(cues).map { group ->
                val look = if (group.isSecond) second else first
                val track = if (group.isSecond) tracks.secondSubtitles else tracks.currentSubtitles
                val old =
                    before.find { it.isSecond == group.isSecond && it.text.shows(group.cues, track?.language, look) }
                val text = old?.text ?: CueText.of(group, track?.language, look, whole, visible)
                var wish = old?.home ?: group.box(text.width, text.height, look.line, whole, visible)
                // The second language stands above a line of the first, also while there is none. So it does not jump.
                if (old == null && group.isSecond && group.placement == null) wish = wish.copy(top = wish.top - line)
                val area = group.area(visible)
                val home = wish.placed(area, group.direction, homes)
                homes += home
                val free = home.placed(area, group.direction, occupied)
                val isSeen = covered.none { it.overlap(free) > 0 }
                if (isSeen) occupied += free
                // What has to wait goes where it is, and comes back at its new place.
                val to = if (isSeen) free.onPixels() else old?.place() ?: home.onPixels()
                val strength = if (isSeen) 1f else 0f
                Block(
                    text = text,
                    isSecond = group.isSecond,
                    home = home,
                    from = old?.place()?.takeIf { old.strength(moved) > 0 } ?: to,
                    to = to,
                    fromStrength = old?.strength(moved) ?: strength,
                    toStrength = strength,
                )
            }
        moved = 0f
        return blocks.any { it.hasToMove }
    }

    /** Where it is on the screen now. */
    private fun Block.place() = to.copy(left = left(moved), top = top(moved))

    /**
     * Draws what [layOut] has prepared.
     *
     * @param moved how far text has come on its way to a new place, from 0 to 1
     */
    public fun draw(canvas: Canvas, moved: Float) {
        this.moved = moved
        for (index in images.indices) canvas.drawBitmap(images[index].bitmap, null, images[index].place, smooth)
        if (blocks.isEmpty()) return
        val saved = canvas.save()
        canvas.clipRect(visible.left, visible.top, visible.right, visible.bottom)
        for (index in blocks.indices) {
            val block = blocks[index]
            val strength = block.strength(moved)
            if (strength == 0f) continue
            if (strength < 1f) canvas.saveLayerAlpha(null, (strength * 255).toInt()) else canvas.save()
            canvas.translate(block.left(moved), block.top(moved))
            block.text.draw(canvas, filled)
            canvas.restore()
        }
        canvas.restoreToCount(saved)
    }

    /** Its place has no whole pixels. So it moves together with the video when that grows. */
    private fun Cue.imageOn(video: RectF, visible: CueBox): Image? {
        val picture = picture ?: return image?.let { Image(it, RectF(video)) }
        val place = picture.on(video)
        // A part of the video can be outside of the view, and there is nothing to read.
        val (right, bottom) = visible.left + visible.width to visible.top + visible.height
        if (place.width() <= visible.width) {
            place.offset(max(visible.left - place.left, 0f) + min(right - place.right, 0f), 0f)
        }
        if (place.height() <= visible.height) {
            place.offset(0f, max(visible.top - place.top, 0f) + min(bottom - place.bottom, 0f))
        }
        return Image(picture.bitmap, place)
    }

    private companion object {
        /** The second language is a little smaller, so that one sees at once which is which. */
        const val SECOND_SIZE = 0.85f

        /** What stays free between text and controls, in lines. */
        const val MARGIN = 0.25f

        /**
         * How high a line is. A film on a television and one on a phone look the same, but a small one needs larger
         * letters than that, and one that is higher than wide needs smaller ones.
         */
        fun lineHeight(visible: CueBox, density: Float): Float =
            max(min(visible.height / 18, visible.width / 14), min(17 * density, visible.height / 10))

        /** Letters are only sharp there. */
        fun CueBox.onPixels(): CueBox = copy(left = round(left), top = round(top))
    }
}
