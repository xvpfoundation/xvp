package com.xvpfoundation.xvp.session

import android.Manifest
import android.content.pm.PackageManager
import android.media.MediaDescription
import android.media.browse.MediaBrowser.MediaItem
import android.media.session.MediaSessionManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Looper
import android.os.Process
import android.service.media.MediaBrowserService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/** Shows the [PlaybackLibrary] of the app to cars, watches and the media controls of Android. */
internal class LibraryService : MediaBrowserService() {
    private val scope = CoroutineScope(SupervisorJob() + LooperDispatcher(Looper.getMainLooper()))
    private val library by lazy { library() }

    override fun onCreate() {
        super.onCreate()
        sessionToken = library?.session?.token
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    override fun onGetRoot(clientPackageName: String, clientUid: Int, rootHints: Bundle?): BrowserRoot? {
        val library = library ?: return null
        if (!isTrusted(clientUid) && !library.allows(clientPackageName, clientUid)) {
            logWarning("$clientPackageName may not look into the library, see PlaybackLibrary.allows")
            return null
        }
        // Android asks like this after a restart, for the one item with which to go on.
        if (rootHints?.getBoolean(BrowserRoot.EXTRA_RECENT) == true) {
            return BrowserRoot(RECENT, Bundle().apply { putBoolean(BrowserRoot.EXTRA_RECENT, true) })
        }
        return BrowserRoot(ROOT, null)
    }

    /** By the same rule as Android itself. */
    private fun isTrusted(uid: Int): Boolean {
        if (uid == Process.myUid() || uid == Process.SYSTEM_UID) return true
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            return getSystemService(MediaSessionManager::class.java).isTrustedForMediaControl(currentBrowserInfo)
        }
        return checkPermission(Manifest.permission.MEDIA_CONTENT_CONTROL, -1, uid) == PackageManager.PERMISSION_GRANTED
    }

    override fun onLoadChildren(parentId: String, result: Result<List<MediaItem>>) {
        val library = library ?: return result.sendResult(null)
        result.detach()
        val _ = scope.launch {
            val children = library.ask { if (parentId == RECENT) recent() else children(parentId.takeIf { it != ROOT }) }
            result.sendResult(children?.map(::item))
        }
    }

    private suspend fun PlaybackLibrary.recent(): List<LibraryItem> {
        val media = lastPlayed()?.current ?: return emptyList()
        return listOf(LibraryItem(RECENT, media.title.orEmpty(), media.artist, media.artwork))
    }

    private fun item(item: LibraryItem): MediaItem {
        val description =
            MediaDescription.Builder()
                .setMediaId(item.id)
                .setTitle(item.title)
                .setSubtitle(item.subtitle)
                .setIconUri(item.artwork?.let(Uri::parse))
                .build()
        return MediaItem(description, if (item.isFolder) MediaItem.FLAG_BROWSABLE else MediaItem.FLAG_PLAYABLE)
    }

    companion object {
        const val ROOT = "${PREFIX}ROOT"

        /** Also the ID of its only item. Whoever plays that gets what played last. */
        const val RECENT = "${PREFIX}RECENT"
    }
}
