package com.xvpfoundation.xvp

import android.app.Activity
import android.graphics.Bitmap
import android.os.Bundle
import android.util.Log
import android.view.Choreographer
import android.view.Gravity
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.WindowManager
import android.widget.FrameLayout
import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Duration.Companion.seconds

/** A screen with nothing but a place for pictures in its middle. */
class StageActivity : Activity(), SurfaceHolder.Callback {

    lateinit var view: SurfaceView

    /** Hears of the surface, and has to let go of it before it returns. */
    @Volatile var onSurface: (SurfaceHolder?) -> Unit = {}

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        view = SurfaceView(this)
        view.holder.addCallback(this)
        val display = resources.displayMetrics
        val width = minOf(display.widthPixels, display.heightPixels) * 4 / 5 // no system bar is there
        val place = FrameLayout.LayoutParams(width, width * 9 / 16, Gravity.CENTER)
        setContentView(FrameLayout(this).apply { addView(view, place) })
    }

    override fun surfaceCreated(holder: SurfaceHolder) = onSurface(holder)

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit

    override fun surfaceDestroyed(holder: SurfaceHolder) = onSurface(null)

    /**
     * What the display shows at the place of the surface, made small. `PixelCopy` is no help here: it does not know what
     * the colors of a decoder mean.
     */
    fun look(width: Int = 32, height: Int = 18): Bitmap {
        waitForFrames(4) // a picture is on its way to the display for a while
        val display = checkNotNull(InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot())
        val (left, top) = IntArray(2).also(view::getLocationOnScreen)
        val copy = checkNotNull(display.copy(Bitmap.Config.ARGB_8888, false))
        return Bitmap.createScaledBitmap(
            Bitmap.createBitmap(copy, left, top, view.width, view.height),
            width,
            height,
            true,
        )
    }

    /** Looks until the display shows what it should, but not longer than two seconds. A busy computer can be late. */
    fun lookFor(width: Int, height: Int, isRight: (Bitmap) -> Boolean): Bitmap {
        val end = System.nanoTime().nanoseconds + 2.seconds
        while (true) {
            val picture = look(width, height)
            if (isRight(picture) || System.nanoTime().nanoseconds > end) return picture
            Log.w("XVPTest", "the picture is late")
        }
    }

    private fun waitForFrames(count: Int) {
        val left = CountDownLatch(count)
        val callback =
            object : Choreographer.FrameCallback {
                override fun doFrame(time: Long) {
                    left.countDown()
                    if (left.count > 0) Choreographer.getInstance().postFrameCallback(this)
                }
            }
        runOnUiThread { Choreographer.getInstance().postFrameCallback(callback) }
        check(left.await(2, TimeUnit.SECONDS)) { "the display stands still" }
    }
}
