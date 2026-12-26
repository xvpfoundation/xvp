@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import android.graphics.SurfaceTexture
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.TextureView
import androidx.annotation.OptIn
import androidx.media3.common.util.Size
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.VideoOutput
import com.xvpfoundation.xvp.XvpPlayer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * Where the pictures go: a surface, or a view that has one from time to time. While the app has set something, it is an
 * output of the player like any other.
 *
 * @param scope runs on the thread of Media3. Views say on the main thread what happens to them
 */
internal class Screen(
    private val player: XvpPlayer,
    private val scope: CoroutineScope,
    private val onChange: () -> Unit,
) {
    private var output: VideoOutput? = null

    // Views read it on the main thread.
    @Volatile private var place: Place? = null

    /** That of the surface. */
    @Volatile
    var size: Size = Size.ZERO
        private set

    /** Whether a picture of the current item is there. The player tells of a change. */
    val hasPicture: Boolean
        get() = output?.hasPicture?.value == true

    fun show(target: Any) {
        if (place?.target === target && target !is Surface) return
        place?.leave()
        val output = output ?: player.addOutput().also { output = it }
        val place =
            when (target) {
                is Surface -> SurfacePlace(target, output)
                is SurfaceHolder -> HolderPlace(target, target, output)
                is SurfaceView -> HolderPlace(target, target.holder, output)
                is TextureView -> TexturePlace(target, output)
                else -> throw IllegalArgumentException("Nothing can be shown in $target")
            }
        this.place = place
        size = Size.ZERO
        place.enter()
    }

    /** @param target null for whatever is there. Something else that was set in the meantime stays */
    fun clear(target: Any?) {
        val place = place ?: return
        if (target != null && target !== place.target) return
        close()
    }

    fun close() {
        place?.leave()
        place = null
        // The place that had the pictures before gets them back.
        output?.close()
        output = null
        size = Size.ZERO
    }

    private fun resized(place: Place, size: Size) {
        if (this.size == size || this.place !== place) return
        this.size = size
        val _ = scope.launch { onChange() }
    }

    private abstract class Place(val target: Any) {
        abstract fun enter()

        abstract fun leave()
    }

    private inner class SurfacePlace(private val surface: Surface, private val output: VideoOutput) : Place(surface) {
        override fun enter() {
            size = Size.UNKNOWN // The app does not say it.
            output.setSurface(surface, width = 0, height = 0)
        }

        override fun leave() = Unit
    }

    private inner class HolderPlace(target: Any, private val holder: SurfaceHolder, private val output: VideoOutput) :
        Place(target), SurfaceHolder.Callback {

        override fun enter() {
            holder.addCallback(this)
            // It is there already if the app has used the view before.
            if (holder.surface?.isValid == true) holder.surfaceFrame.let { show(it.width(), it.height()) }
            else output.clearSurface()
        }

        override fun leave() = holder.removeCallback(this)

        override fun surfaceCreated(holder: SurfaceHolder) = Unit

        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = show(width, height)

        override fun surfaceDestroyed(holder: SurfaceHolder) {
            output.clearSurface()
            resized(this, Size.ZERO)
        }

        private fun show(width: Int, height: Int) {
            output.setSurface(holder.surface, width, height)
            resized(this, Size(width, height))
        }
    }

    private inner class TexturePlace(private val view: TextureView, private val output: VideoOutput) :
        Place(view), TextureView.SurfaceTextureListener {
        private var surface: Surface? = null

        override fun enter() {
            view.surfaceTextureListener = this
            val texture = view.surfaceTexture?.takeIf { view.isAvailable }
            if (texture == null) output.clearSurface() else onSurfaceTextureAvailable(texture, view.width, view.height)
        }

        override fun leave() {
            if (view.surfaceTextureListener === this) view.surfaceTextureListener = null
            end()
        }

        override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
            val surface = Surface(texture).also { surface = it }
            output.setSurface(surface, width, height)
            resized(this, Size(width, height))
        }

        override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) {
            surface?.let { output.setSurface(it, width, height) }
            resized(this, Size(width, height))
        }

        override fun onSurfaceTextureUpdated(texture: SurfaceTexture) = Unit

        override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
            end()
            resized(this, Size.ZERO)
            return true
        }

        private fun end() {
            val surface = surface ?: return
            output.clearSurface()
            surface.release()
            this.surface = null
        }
    }
}
