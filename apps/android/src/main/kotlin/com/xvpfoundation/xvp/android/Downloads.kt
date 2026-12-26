package com.xvpfoundation.xvp.android

import android.Manifest
import android.content.Context
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.net.toUri
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.downloads.Download
import com.xvpfoundation.xvp.downloads.DownloadStatus
import com.xvpfoundation.xvp.downloads.Downloads

/** Takes what plays along, for a journey without a network. Nothing is there for a file or a live stream. */
@Composable
fun DownloadButton(player: XvpPlayer, downloads: Downloads) {
    val state by player.state.collectAsStateWithLifecycle()
    val items by downloads.items.collectAsStateWithLifecycle()
    val media = state.media ?: return
    if (state.isLive || !media.uri.toUri().isWeb) return
    // The download shows how far it is in a notification, and goes on without one all the same.
    val question = rememberLauncherForActivityResult(RequestPermission()) {}
    fun download() {
        downloads.add(media.copy(title = state.title))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) question.launch(Manifest.permission.POST_NOTIFICATIONS)
    }

    val item = items.find { it.media.id == media.id }
    when (val status = item?.status) {
        null -> Button(stringResource(R.string.download), ::download, R.drawable.download)
        DownloadStatus.Waiting,
        DownloadStatus.Running ->
            Button(stringResource(R.string.download_pause, item.percent), { downloads.pause(media.id) }, R.drawable.download)
        DownloadStatus.Paused,
        is DownloadStatus.Failed -> {
            Button(stringResource(R.string.download_go_on), { downloads.resume(media.id) }, R.drawable.download)
            if (status is DownloadStatus.Failed) Text(status.error.userMessage(LocalContext.current), maxLines = 3)
        }
        DownloadStatus.Done -> Button(stringResource(R.string.download_done), {}, R.drawable.download, enabled = false)
    }
}

/** For the list at home. */
fun Download.about(context: Context): String =
    when (val status = status) {
        DownloadStatus.Waiting -> context.getString(R.string.download_waiting)
        DownloadStatus.Running -> context.getString(R.string.download_running, percent)
        DownloadStatus.Paused -> context.getString(R.string.download_paused, percent)
        DownloadStatus.Done -> context.getString(R.string.download_done)
        is DownloadStatus.Failed -> status.error.userMessage(context)
    }

private val Download.percent: Int
    get() = ((fraction ?: 0f) * 100).toInt()
