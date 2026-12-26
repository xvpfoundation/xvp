package com.xvpfoundation.xvp

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.RectF
import android.util.AttributeSet
import android.view.Gravity
import android.view.View
import android.view.accessibility.CaptioningManager
import android.widget.FrameLayout
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/**
 * Shows a video and its subtitles in a layout, without controls. It never closes the player.
 *
 * A side with `wrap_content` follows from the shape of the video, which is 16 to 9 until it is known. The screen stays
 * on while a video plays, but not for sound alone. In XML: `app:xvp_fit` and `app:xvp_surfaceType`.
 */
@OptIn(InternalXvpApi::class)
public class XvpVideoView
@JvmOverloads
constructor(context: Context, attrs: AttributeSet? = null, defStyleAttr: Int = 0) :
    FrameLayout(context, attrs, defStyleAttr) {

    private val place = VideoPlace()
    private val front = Front(context)

    /** What shows the pictures. Null only while the constructor reads the attributes. */
    private var video: View? = null
    private var state = PlayerState()
    private var cues = emptyList<Cue>()
    private var following: Job? = null

    /** The player to show. The view lets go of it while it is not in a window, so it leaks nothing. */
    public var player: XvpPlayer? = null
        set(value) {
            if (field === value) return
            field = value
            place.player = value
            follow()
        }

    /** How the video fills the view if that has another shape. [VideoFit.Fit] by default. */
    public var fit: VideoFit = VideoFit.Fit
        set(value) {
            if (field == value) return
            field = value
            requestLayout()
        }

    /** Set it before the first picture. A change makes a new surface. */
    public var surfaceType: SurfaceType = SurfaceType.Surface
        set(value) {
            if (field == value) return
            field = value
            if (video != null) renewVideo()
        }

    /** Follows the caption settings of the device until you set one. */
    public var subtitleStyle: SubtitleStyle
        get() = chosenStyle ?: systemStyle
        set(value) {
            chosenStyle = value
            front.layOutCues()
        }

    private var chosenStyle: SubtitleStyle? = null
    private var systemStyle = SubtitleStyle.system(context)
    private val captions: CaptioningManager? = context.getSystemService(CaptioningManager::class.java)
    private val captionsListener =
        object : CaptioningManager.CaptioningChangeListener() {
            override fun onEnabledChanged(enabled: Boolean) = readSystemStyle()

            override fun onFontScaleChanged(fontScale: Float) = readSystemStyle()

            override fun onUserStyleChanged(userStyle: CaptioningManager.CaptionStyle) = readSystemStyle()
        }

    /**
     * Whether this view shows a picture of the current item. When an item follows by itself, the last picture of the one
     * before stays for a moment, so that there is no black between the two.
     */
    public val hasPicture: StateFlow<Boolean> by place::hasPicture

    init {
        val values = context.obtainStyledAttributes(attrs, R.styleable.XvpVideoView, defStyleAttr, 0)
        fit = VideoFit.entries[values.getInt(R.styleable.XvpVideoView_xvp_fit, 0)]
        surfaceType = SurfaceType.entries[values.getInt(R.styleable.XvpVideoView_xvp_surfaceType, 0)]
        values.recycle()
        if (background == null) setBackgroundColor(Color.BLACK)
        renewVideo()
        addView(front)
    }

    private fun renewVideo() {
        removeView(video)
        val new =
            when (surfaceType) {
                SurfaceType.Surface -> VideoSurfaceView(context, place)
                SurfaceType.Texture -> VideoTextureView(context, place)
            }
        addView(new, 0, LayoutParams(0, 0, Gravity.CENTER))
        video = new
    }

    /** Begins to follow the player and the caption settings of the device. */
    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        readSystemStyle()
        captions?.addCaptioningChangeListener(captionsListener)
        follow()
    }

    /** Stops following the player and the caption settings of the device. */
    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        captions?.removeCaptioningChangeListener(captionsListener)
        following?.cancel()
    }

    private fun readSystemStyle() {
        systemStyle = SubtitleStyle.system(context)
        front.layOutCues()
    }

    private fun follow() {
        following?.cancel()
        val player = player
        if (player == null) {
            show(PlayerState())
            show(emptyList())
            return
        }
        if (!isAttachedToWindow) return
        following =
            CoroutineScope(MainThread).launch {
                launch { player.state.collect(::show) }
                launch { player.cues.collect(::show) }
                launch { hasPicture.collect { front.invalidate() } }
            }
    }

    private fun show(new: PlayerState) {
        val old = state
        state = new
        front.keepScreenOn = new.isPlaying && new.videoSize != null // the app can use the flag of this view itself
        if (new.videoSize != old.videoSize) requestLayout()
        if (new.tracks != old.tracks) front.layOutCues()
    }

    private fun show(new: List<Cue>) {
        if (new == cues) return
        cues = new
        front.layOutCues()
    }

    /**
     * Finds the size of a side with `wrap_content` from the shape of the video, and that of the pictures from [fit].
     */
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val ratio = state.videoSize?.aspectRatio ?: USUAL_RATIO
        val aside = paddingLeft + paddingRight
        val above = paddingTop + paddingBottom
        var width = max(room(widthMeasureSpec) - aside, 0f)
        var height = max(room(heightMeasureSpec) - above, 0f)
        val isWidthOpen = MeasureSpec.getMode(widthMeasureSpec) != MeasureSpec.EXACTLY
        val isHeightOpen = MeasureSpec.getMode(heightMeasureSpec) != MeasureSpec.EXACTLY
        if (isWidthOpen) width = min(width, height * ratio)
        if (width.isInfinite()) width = USUAL_WIDTH * resources.displayMetrics.density // nobody sets any limit
        if (isHeightOpen) height = min(height, width / ratio)

        val pictureWidth =
            when (fit) {
                VideoFit.Fit -> min(width, height * ratio)
                VideoFit.Crop -> max(width, height * ratio)
                VideoFit.Stretch -> width
            }
        val shape = checkNotNull(video).layoutParams
        shape.width = pictureWidth.roundToInt()
        shape.height = (if (fit == VideoFit.Stretch) height else pictureWidth / ratio).roundToInt()
        super.onMeasure(exactly(width.roundToInt() + aside), exactly(height.roundToInt() + above))
    }

    /** Places the pictures, and the subtitles on them. */
    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        front.layOutCues()
    }

    /** Lies on the pictures: black until the first one is there, and then the subtitles. */
    private inner class Front(context: Context) : View(context) {
        private val painter = SubtitlePainter()
        private val picture = RectF()

        fun layOutCues() {
            val video = video ?: return
            picture.set(video.left.toFloat(), video.top.toFloat(), video.right.toFloat(), video.bottom.toFloat())
            picture.offset(-left.toFloat(), -top.toFloat())
            painter.layOut(
                cues = cues,
                tracks = state.tracks,
                style = subtitleStyle,
                picture = picture,
                width = width.toFloat(),
                height = height.toFloat(),
                controls = emptyList(),
                density = resources.displayMetrics.density,
            )
            contentDescription = cues.joinToString("\n") { it.text }.ifBlank { null }
            invalidate()
        }

        override fun onDraw(canvas: Canvas) {
            if (!hasPicture.value) canvas.drawColor(Color.BLACK)
            painter.draw(canvas, moved = 1f)
        }
    }

    private companion object {
        const val USUAL_RATIO = 16f / 9

        /** In dp. */
        const val USUAL_WIDTH = 320f

        fun room(measureSpec: Int): Float =
            if (MeasureSpec.getMode(measureSpec) == MeasureSpec.UNSPECIFIED) Float.POSITIVE_INFINITY
            else MeasureSpec.getSize(measureSpec).toFloat()

        fun exactly(size: Int): Int = MeasureSpec.makeMeasureSpec(size, MeasureSpec.EXACTLY)
    }
}
