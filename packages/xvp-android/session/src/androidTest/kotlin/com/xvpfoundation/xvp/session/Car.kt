package com.xvpfoundation.xvp.session

import android.content.ComponentName
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.media.MediaMetadata
import android.media.browse.MediaBrowser
import android.media.session.MediaController
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.service.media.MediaBrowserService.BrowserRoot
import java.util.concurrent.CompletableFuture
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit

/**
 * A car, or Android after a restart: it finds the library by its service, in a process of its own, and has nothing but
 * the classes of Android. A test calls it by the name of a command and hears what it sees then.
 */
class Car : ContentProvider() {
    private val main = Handler(Looper.getMainLooper())
    private var browser: MediaBrowser? = null
    private var controller: MediaController? = null

    override fun call(method: String, arg: String?, extras: Bundle?): Bundle {
        val result = Bundle()
        when (method) {
            "connect" -> result.putString("root", connect(isRecent = arg == "recent"))
            "list" -> result.putStringArrayList("items", ArrayList(list(checkNotNull(arg))))
            else -> onMain { control(method, arg) }
        }
        result.putInt("process", Process.myPid())
        onMain { controller?.let { look(it, result) } }
        return result
    }

    private fun control(method: String, arg: String?) {
        val controls = controller?.transportControls ?: return
        when (method) {
            "play" -> controls.play()
            "pause" -> controls.pause()
            "stop" -> controls.stop()
            "next" -> controls.skipToNext()
            "seek" -> controls.seekTo(checkNotNull(arg).toLong())
            "choose" -> controls.playFromMediaId(arg, null)
            "search" -> controls.playFromSearch(arg, null)
            "press" -> controls.sendCustomAction(checkNotNull(arg), null)
            "leave" -> {
                browser?.disconnect()
                browser = null
                controller = null
            }
        }
    }

    private fun connect(isRecent: Boolean): String {
        val context = checkNotNull(context)
        val root = CompletableFuture<String>()
        onMain {
            browser?.disconnect()
            val callback =
                object : MediaBrowser.ConnectionCallback() {
                    override fun onConnected() {
                        val browser = checkNotNull(browser)
                        controller = MediaController(context, browser.sessionToken)
                        root.complete(browser.root)
                    }

                    override fun onConnectionFailed() {
                        root.completeExceptionally(IllegalStateException("The library is closed"))
                    }
                }
            val hints = Bundle().apply { putBoolean(BrowserRoot.EXTRA_RECENT, isRecent) }
            val service = ComponentName(context, LibraryService::class.java)
            browser = MediaBrowser(context, service, callback, hints).apply { connect() }
        }
        return root.get(10, TimeUnit.SECONDS)
    }

    private fun list(parent: String): List<String> {
        val items = CompletableFuture<List<String>>()
        val callback =
            object : MediaBrowser.SubscriptionCallback() {
                override fun onChildrenLoaded(parentId: String, children: List<MediaBrowser.MediaItem>) {
                    items.complete(children.map { "${it.mediaId} ${it.description.title} ${it.isPlayable}" })
                }

                override fun onError(parentId: String) {
                    items.completeExceptionally(IllegalStateException("There is no $parentId"))
                }
            }
        onMain { browser?.subscribe(parent, callback) }
        return items.get(10, TimeUnit.SECONDS).also { onMain { browser?.unsubscribe(parent) } }
    }

    private fun look(controller: MediaController, into: Bundle) {
        val state = controller.playbackState ?: return
        into.putInt("state", state.state)
        into.putLong("position", state.position)
        into.putStringArrayList("buttons", ArrayList(state.customActions.map { it.name.toString() }))
        into.putString("title", controller.metadata?.getString(MediaMetadata.METADATA_KEY_TITLE))
        into.putLong("duration", controller.metadata?.getLong(MediaMetadata.METADATA_KEY_DURATION) ?: 0)
        into.putInt("queue", controller.queue?.size ?: 0)
    }

    @IgnorableReturnValue
    private fun <T> onMain(block: () -> T): T = FutureTask(block).also(main::post).get(10, TimeUnit.SECONDS)

    override fun onCreate(): Boolean = true

    override fun query(uri: Uri, p: Array<String>?, s: String?, a: Array<String>?, o: String?): Cursor? = null

    override fun getType(uri: Uri): String? = null

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null

    override fun delete(uri: Uri, selection: String?, args: Array<String>?): Int = 0

    override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<String>?): Int = 0

    companion object {
        fun tell(context: Context, command: String, argument: Any? = null): Bundle {
            val address = Uri.parse("content://${context.packageName}.car")
            return checkNotNull(context.contentResolver.call(address, command, argument?.toString(), null))
        }
    }
}
