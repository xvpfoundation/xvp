package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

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
