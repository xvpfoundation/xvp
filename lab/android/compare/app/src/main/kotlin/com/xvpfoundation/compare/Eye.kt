package com.xvpfoundation.compare

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Rect
import android.os.Handler
import android.os.HandlerThread
import android.view.PixelCopy
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import java.util.concurrent.SynchronousQueue

/** What the lowest part of a picture says about it, see films.mjs. */
class Picture(val number: Int, val film: Int, val quality: Int)

/**
 * Sees what a viewer sees, and knows nothing of players: the picture on the surface, as soon as no view covers it any
 * more. Only for one thread, and not for the main thread.
 */
class Eye(private val activity: Activity) {
    private val handler = Handler(HandlerThread("eye").apply { start() }.looper)
    private val answers = SynchronousQueue<Int>()
    private val small = Bitmap.createBitmap(COLUMNS * WIDTH, HEIGHT, Bitmap.Config.ARGB_8888)
    private val dot = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)

    /** When the surface had a picture for the first time, even if a view still covered it. */
    var firstAt = 0L
        private set

    fun look(): Picture? {
        val surface = find(activity.window.decorView) ?: return null
        if (surface.width <= 0 || !surface.holder.surface.isValid) return null
        val picture = if (copy { PixelCopy.request(surface, small, ::answer, handler) }) read() else null
        if (picture != null && firstAt == 0L) firstAt = System.nanoTime()
        return picture?.takeUnless { isCovered(surface) }
    }

    private fun answer(result: Int) = answers.put(result)

    private fun copy(request: () -> Unit): Boolean =
        try {
            request()
            answers.take() == PixelCopy.SUCCESS
        } catch (_: IllegalArgumentException) {
            false // the surface went away since a moment ago
        }

    private fun light(column: Int) = Color.green(small.getPixel(column * WIDTH + WIDTH / 2, HEIGHT * 96 / 100))

    private fun read(): Picture? {
        if (light(0) < 180 || light(1) > 70) return null
        fun bits(from: Int, count: Int) = (0 until count).sumOf { if (light(from + it) > 128) 1 shl it else 0 }
        return Picture(number = bits(2, 12), film = bits(14, 2), quality = bits(16, 2))
    }

    /** A surface lies behind the window, which has a hole there. A black cover closes the hole. */
    private fun isCovered(surface: SurfaceView): Boolean {
        val corner = IntArray(2).also(surface::getLocationInWindow)
        val x = corner[0] + surface.width / 2
        val y = corner[1] + surface.height / 2
        val isCopied = copy {
            PixelCopy.request(activity.window, Rect(x, y, x + 1, y + 1), dot, ::answer, handler)
        }
        return !isCopied || Color.alpha(dot.getPixel(0, 0)) > 0
    }

    private fun find(view: View): SurfaceView? =
        when (view) {
            is SurfaceView -> view
            is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { find(view.getChildAt(it) ?: return null) }
            else -> null
        }

    private companion object {
        const val COLUMNS = 18
        const val WIDTH = 8
        const val HEIGHT = 81
    }
}
