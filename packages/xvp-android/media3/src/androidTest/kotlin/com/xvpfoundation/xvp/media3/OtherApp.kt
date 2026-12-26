package com.xvpfoundation.xvp.media3

import android.content.ComponentName
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Process
import androidx.core.net.toUri
import androidx.media3.common.MediaItem
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit

/**
 * A car, a watch or an assistant: a controller in a process of its own. A test calls it by the name of a command and
 * hears what the controller sees then.
 */
class OtherApp : ContentProvider() {
    private val main = Handler(Looper.getMainLooper())
    private var connection: ListenableFuture<MediaController>? = null

    override fun call(method: String, arg: String?, extras: Bundle?): Bundle {
        val context = checkNotNull(context)
        val future = onMain {
            val token = SessionToken(context, ComponentName(context, PodcastService::class.java))
            connection ?: MediaController.Builder(context, token).buildAsync().also { connection = it }
        }
        val controller = future.get(10, TimeUnit.SECONDS)
        return onMain {
            val ids = { List(controller.mediaItemCount) { controller.getMediaItemAt(it).mediaId }.joinToString(",") }
            when (method) {
                // It knows the names of the episodes and not where they are.
                "open" -> controller.setMediaItems(checkNotNull(arg).split(",").map(::named))
                "add" -> controller.addMediaItem(named(checkNotNull(arg)))
                "remove" -> controller.removeMediaItem(checkNotNull(arg).toInt())
                "move" -> controller.moveMediaItem(checkNotNull(arg).toInt(), 0)
                "next" -> controller.seekToNextMediaItem()
                "prepare" -> controller.prepare()
                "play" -> controller.play()
                "pause" -> controller.pause()
                "stop" -> controller.stop()
                "clear" -> controller.clearMediaItems()
                "leave" -> controller.release().also { connection = null }
            }
            Bundle().apply {
                putInt("process", Process.myPid())
                putString("ids", ids())
                putString("current", controller.currentMediaItem?.mediaId)
                putString("title", controller.mediaMetadata.title?.toString())
                putBoolean("isPlaying", controller.isPlaying)
                putLong("position", controller.currentPosition)
                putLong("duration", controller.duration)
            }
        }
    }

    private fun named(id: String) = MediaItem.Builder().setMediaId(id).build()

    private fun <T> onMain(block: () -> T): T = FutureTask(block).also(main::post).get(10, TimeUnit.SECONDS)

    override fun onCreate(): Boolean = true

    override fun query(uri: Uri, p: Array<String>?, s: String?, a: Array<String>?, o: String?): Cursor? = null

    override fun getType(uri: Uri): String? = null

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null

    override fun delete(uri: Uri, selection: String?, args: Array<String>?): Int = 0

    override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<String>?): Int = 0

    companion object {
        fun tell(context: Context, command: String, argument: Any? = null): Bundle {
            val address = "content://${context.packageName}.other".toUri()
            return checkNotNull(context.contentResolver.call(address, command, argument?.toString(), null))
        }
    }
}
