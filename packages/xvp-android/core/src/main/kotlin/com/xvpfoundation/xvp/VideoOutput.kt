package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import android.view.PixelCopy
import android.view.Surface
import kotlin.coroutines.resume
import kotlinx.coroutines.ExperimentalForInheritanceCoroutinesApi
import kotlinx.coroutines.flow.FlowCollector
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

/**
 * A place for the pictures of a player, see [XvpPlayer.addOutput]. The place keeps its rank while its surface comes and
 * goes, as it does whenever the app is in the background.
 */
public class VideoOutput
internal constructor(
    private val outputs: VideoOutputs,
    /** Which place of the player has them. */
    internal val pictures: StateFlow<VideoOutput?>,
) : AutoCloseable {

    /**
     * Whether the surface shows a picture of the current item. When an item follows by itself, the last picture of the one
     * before stays for a moment, so that there is no black between the two.
     */
    public val hasPicture: StateFlow<Boolean> = IsHere(this, pictures)

    // The lock of the outputs guards both.
    internal var surface: Surface? = null
    internal var size: ViewSize? = null

    /** The surface to draw on and its size in pixels. The player loads no more than fits. Call it again for a new size. */
    public fun setSurface(surface: Surface, width: Int, height: Int) {
        outputs.change(this, surface, ViewSize(width, height).takeIf { width > 0 && height > 0 })
    }

    /**
     * Call it in `surfaceDestroyed`. When it returns, nothing draws on the surface any more. It takes half a second at
     * most.
     */
    public fun clearSurface() {
        outputs.change(this, null, null)
    }

    /** Gives the place back. Does [clearSurface] first. */
    override fun close() {
        outputs.remove(this)
    }
}

/**
 * All places of a player, the newest one at the end. Its lock is held while the engine leaves a surface, which can take
 * half a second. So it is not the lock of the [PlayerCore], and nobody who has that one may want this one.
 */
@OptIn(InternalXvpApi::class)
internal class VideoOutputs(private val engine: PlayerEngine, private val core: PlayerCore) {

    private val places = ArrayList<VideoOutput>()

    /** Where the engine draws. */
    private var surface: Surface? = null

    fun add(): VideoOutput {
        val output = VideoOutput(this, core.pictures)
        synchronized(this) { places += output }
        return output
    }

    fun change(output: VideoOutput, surface: Surface?, size: ViewSize?) {
        synchronized(this) {
            if (output !in places) return
            output.surface = surface
            output.size = size
            choose()
        }
        core.publish()
    }

    fun remove(output: VideoOutput) {
        synchronized(this) {
            if (!places.remove(output)) return
            choose()
        }
        core.publish()
    }

    /** A place without a surface waits for one, and until then the one before it goes on. */
    private fun choose() {
        val output = places.lastOrNull { it.surface != null }
        if (output?.surface !== surface) {
            surface = output?.surface
            engine.show(surface)
        }
        core.showAt(output, output?.size)
    }

    /**
     * What is on the surface now, in the size of the video. Null if there is nothing, or if nobody may copy it. The memory
     * and the copy take some milliseconds each, so this is no work for the main thread.
     */
    suspend fun snapshot(size: VideoSize): Bitmap? =
        withContext(engine.dispatcher) {
            val surface = synchronized(this@VideoOutputs) { surface } ?: return@withContext null
            val bitmap = Bitmap.createBitmap(size.width, size.height, Bitmap.Config.ARGB_8888)
            val result =
                suspendCancellableCoroutine<Int> { continuation ->
                    try {
                        // Only the answer comes there.
                        val main = Handler(Looper.getMainLooper())
                        PixelCopy.request(surface, bitmap, { continuation.resume(it) }, main)
                    } catch (_: IllegalArgumentException) {
                        // The surface is gone since a moment ago.
                        continuation.resume(PixelCopy.ERROR_SOURCE_INVALID)
                    }
                }
            bitmap.takeIf { result == PixelCopy.SUCCESS }
        }
}

/** Whether the pictures are at [output]. */
@OptIn(ExperimentalForInheritanceCoroutinesApi::class)
private class IsHere(private val output: VideoOutput, private val pictures: StateFlow<VideoOutput?>) :
    StateFlow<Boolean> {

    override val value: Boolean
        get() = pictures.value === output

    override val replayCache: List<Boolean>
        get() = listOf(value)

    override suspend fun collect(collector: FlowCollector<Boolean>): Nothing {
        var last: Boolean? = null
        pictures.collect {
            val isHere = it === output
            if (isHere != last) {
                last = isHere
                collector.emit(isHere)
            }
        }
    }
}
