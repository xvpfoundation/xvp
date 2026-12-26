@file:Suppress("unused")

package com.xvpfoundation.xvp.readme

import android.app.Application
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.downloads.DownloadOptions
import com.xvpfoundation.xvp.downloads.DownloadStatus
import com.xvpfoundation.xvp.downloads.Downloads
import com.xvpfoundation.xvp.downloads.DownloadsHost

// The Kotlin code of `README.md`, word for word, so that what somebody copies compiles.

class FilmApp : Application(), DownloadsHost {
    override val downloads by lazy { Downloads(this) }

    fun newPlayer() = XvpPlayer(this, loader = downloads.loader)
}

private fun FilmApp.download(film: Media) {
    downloads.add(film, DownloadOptions(maxHeight = 1080, audioLanguages = listOf("en", "fr")))
}

private fun FilmApp.lines(): List<String> =
    downloads.items.value.map { download ->
        val percent = ((download.fraction ?: 0f) * 100).toInt()
        val text =
            when (val status = download.status) {
                DownloadStatus.Waiting -> "Waiting"
                DownloadStatus.Running -> "$percent %"
                DownloadStatus.Paused -> "Paused at $percent %"
                DownloadStatus.Done -> "On this device"
                is DownloadStatus.Failed -> status.error.userMessage(this)
            }
        "${download.media.title}: $text"
    }
