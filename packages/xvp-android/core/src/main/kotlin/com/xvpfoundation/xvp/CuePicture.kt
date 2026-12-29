package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Where to draw each picture on the [video], keeping both languages in [view]. The list has one entry for each cue,
 * null for text. The adapter of Media3 uses the same places in fractions of the video.
 */
@InternalXvpApi
public fun List<Cue>.visibleImages(video: RectF, view: RectF): List<Pair<Bitmap, RectF>?> {
    val images = map { cue ->
        val picture = cue.picture ?: return@map cue.image?.let { it to RectF(video) }
        val place = picture.on(video)
        // Keep the text in sight even if the player cuts off the edges of the video.
        if (place.width() <= view.width()) {
            place.offset(max(view.left - place.left, 0f) + min(view.right - place.right, 0f), 0f)
        }
        if (place.height() <= view.height()) {
            place.offset(0f, max(view.top - place.top, 0f) + min(view.bottom - place.bottom, 0f))
        }
        picture.bitmap to place
    }
    if (view.isEmpty || images.size < 2) return images
    val first = RectF()
    val second = RectF()
    images.forEachIndexed { at, image ->
        if (image != null) (if (this[at].isSecond) second else first).union(image.second)
    }
    if (!RectF.intersects(first, second) || first.isEmpty || second.isEmpty) return images
    // Keep the parts of a sign together. Move just the second language if it fits above or below the first.
    val above = first.top - second.height()
    val below = first.bottom + second.height()
    if (above >= view.top || below <= view.bottom) {
        val move = (if (above >= view.top) above else first.bottom) - second.top
        images.forEachIndexed { at, image -> if (this[at].isSecond) image?.second?.offset(0f, move) }
    } else {
        // Some tracks fill the entire frame. Give each half of the screen and preserve its aspect ratio.
        images.forEachIndexed { at, image ->
            val place = image?.second ?: return@forEachIndexed
            val upper = this[at].isSecond
            val bounds = if (upper) second else first
            val scale = minOf(1f, view.height() / 2 / bounds.height(), view.width() / bounds.width())
            val x = view.centerX() + (place.left - bounds.centerX()) * scale
            val y = view.centerY() + (place.top - if (upper) bounds.bottom else bounds.top) * scale
            place.set(x, y, x + place.width() * scale, y + place.height() * scale)
        }
    }
    return images
}

/**
 * A subtitle that is a picture, as the engine gives it: only what there is to see of it, and where that lies on the
 * video.
 *
 * @property number names it among those of the same item
 */
internal class CuePicture(val number: Int, val bitmap: Bitmap, private val place: EngineCue.Picture) {

    /** Where it is if the whole video is there. */
    fun on(video: RectF): RectF {
        val left = video.left + place.left * video.width()
        val top = video.top + place.top * video.height()
        val right = left + place.width * video.width()
        val bottom = top + place.height * video.height()
        return RectF(left.toFloat(), top.toFloat(), right.toFloat(), bottom.toFloat())
    }

    /** The same with nothing around it, as large as the whole video. Only apps that draw cues themselves want that. */
    val whole: Bitmap by lazy {
        val width = bitmap.width / place.width
        val height = bitmap.height / place.height
        val scale = min(1.0, LONGEST / max(width, height))
        val whole =
            Bitmap.createBitmap(
                (width * scale).roundToInt().coerceAtLeast(1),
                (height * scale).roundToInt().coerceAtLeast(1),
                Bitmap.Config.ARGB_8888,
            )
        val all = RectF(0f, 0f, whole.width.toFloat(), whole.height.toFloat())
        Canvas(whole).drawBitmap(bitmap, null, on(all), Paint(Paint.FILTER_BITMAP_FLAG))
        whole
    }

    private companion object {
        /** No subtitle was made for a larger video. */
        const val LONGEST = 4096.0
    }
}

/** Null if the pixels have come before. */
internal fun EngineCue.Picture.toPicture(): CuePicture? {
    // The TTML reader has checked the PNG's dimensions and budget before passing it on.
    val bitmap = pixels?.toBitmap() ?: png?.let { decodePicture(it, size = 4096) } ?: return null
    // On a small screen one pixel stands for many of them, and they all count.
    bitmap.setHasMipMap(true)
    return CuePicture(number, bitmap, this)
}
