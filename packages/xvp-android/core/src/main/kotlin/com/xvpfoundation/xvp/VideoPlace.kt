package com.xvpfoundation.xvp

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.SurfaceTexture
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.TextureView
import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/**
 * What brings a player and the surface of a view together. The player hears of it only while the view is in a window,
 * so it holds no view that nobody can see.
 */
@InternalXvpApi
public class VideoPlace {

    /** The player whose pictures come here. Null for none. */
    public var player: XvpPlayer? = null
        set(value) {
            if (field === value) return
            field = value
            renew()
        }

    internal var isInWindow: Boolean = false
        set(value) {
            if (field == value) return
            field = value
            renew()
        }

    private val _hasPicture = MutableStateFlow(false)

    /**
     * Whether the view shows a picture of the current item. When an item follows by itself, the last picture of the one
     * before stays for a moment. It changes on the main thread.
     *
     * When a newer place gets the pictures, the last one stays here. So the screen that a viewer leaves is not black
     * while the next one comes.
     */
    public val hasPicture: StateFlow<Boolean> = _hasPicture.asStateFlow()

    private var output: VideoOutput? = null
    private var following: Job? = null
    private var surface: Surface? = null
    private var width = 0
    private var height = 0

    internal fun setSurface(surface: Surface, width: Int, height: Int) {
        this.surface = surface
        this.width = width
        this.height = height
        output?.setSurface(surface, width, height)
    }

    /** Returns when nothing draws on the surface any more. */
    internal fun clearSurface() {
        surface = null
        output?.clearSurface()
        _hasPicture.value = false
    }

    private fun renew() {
        following?.cancel()
        output?.close()
        _hasPicture.value = false
        val new = player.takeIf { isInWindow }?.addOutput()
        output = new
        surface?.let { new?.setSurface(it, width, height) } // a surface that stays does not come again
        following = new?.let { CoroutineScope(MainThread).launch { it.pictures.collect { at -> see(at, it) } } }
    }

    private fun see(place: VideoOutput?, own: VideoOutput) {
        if (place == null) _hasPicture.value = false
        if (place === own) _hasPicture.value = true
    }
}

/**
 * The exact and cheap way to show pictures, see [SurfaceType.Surface].
 *
 * @property place what brings the surface of this view to a player
 */
@InternalXvpApi
@SuppressLint("ViewConstructor") // nobody names it in XML
public class VideoSurfaceView(context: Context, public val place: VideoPlace) :
    SurfaceView(context), SurfaceHolder.Callback {

    init {
        holder.addCallback(this)
        // Not hidden and shown again, so that a list or a page that comes back has its picture at once.
        if (Build.VERSION.SDK_INT >= 34) setSurfaceLifecycle(SURFACE_LIFECYCLE_FOLLOWS_ATTACHMENT)
    }

    /** Tells [place] that the view is in a window, so that the player may use it. */
    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        place.isInWindow = true
    }

    /** Tells [place] that the view has left its window, so that the player lets go of it. */
    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow() // takes the surface away
        place.isInWindow = false
    }

    /** [surfaceChanged] follows at once, and it has the size. */
    override fun surfaceCreated(holder: SurfaceHolder): Unit = Unit

    /** Gives the surface to [place], with its size in pixels. */
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int): Unit =
        place.setSurface(holder.surface, width, height)

    /** Takes the surface away from [place]. Returns when nothing draws on it any more. */
    override fun surfaceDestroyed(holder: SurfaceHolder): Unit = place.clearSurface()
}

/**
 * The way that can fade and turn, see [SurfaceType.Texture].
 *
 * @property place what brings the surface of this view to a player
 */
@InternalXvpApi
@SuppressLint("ViewConstructor") // nobody names it in XML
public class VideoTextureView(context: Context, public val place: VideoPlace) :
    TextureView(context), TextureView.SurfaceTextureListener {

    private var surface: Surface? = null

    init {
        surfaceTextureListener = this
    }

    /** Tells [place] that the view is in a window, so that the player may use it. */
    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        place.isInWindow = true
    }

    /** Tells [place] that the view has left its window, so that the player lets go of it. */
    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow() // takes the surface away
        place.isInWindow = false
    }

    /** Makes a surface of the [texture] and gives it to [place], with its size in pixels. */
    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
        val new = Surface(texture)
        surface = new
        place.setSurface(new, width, height)
    }

    /** Tells [place] the new size in pixels. */
    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) {
        surface?.let { place.setSurface(it, width, height) }
    }

    /** Does nothing. [VideoPlace.hasPicture] says whether there is a picture. */
    override fun onSurfaceTextureUpdated(texture: SurfaceTexture): Unit = Unit

    /** Takes the surface away from [place] and releases it. Returns true, so that the view releases the [texture]. */
    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
        place.clearSurface()
        surface?.release()
        surface = null
        return true
    }
}

/** The main thread. The artifact of coroutines that has `Dispatchers.Main` would be only for this. */
internal object MainThread : CoroutineDispatcher() {
    private val handler = Handler(Looper.getMainLooper())

    override fun isDispatchNeeded(context: CoroutineContext): Boolean = !handler.looper.isCurrentThread

    override fun dispatch(context: CoroutineContext, block: Runnable) {
        val _ = handler.post(block)
    }
}
