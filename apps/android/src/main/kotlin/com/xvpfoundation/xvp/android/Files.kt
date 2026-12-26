package com.xvpfoundation.xvp.android

import android.content.ActivityNotFoundException
import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext

/** Many apps do not know the types of Matroska and of playlists, so these are here by name. */
val FilmTypes =
    arrayOf(
        "video/*",
        "audio/*",
        "application/x-matroska",
        "application/ogg",
        "application/octet-stream",
        "application/x-mpegurl",
        "application/vnd.apple.mpegurl",
        "application/xspf+xml",
    )

/** Android knows few types of subtitles, so the viewer sees all files. */
val SubtitleTypes = arrayOf("*/*")

/** Returns what lets the viewer choose a file. */
@Composable
fun rememberFilePicker(types: Array<String>, onPick: (Uri) -> Unit): () -> Unit {
    val context = LocalContext.current
    val picker = rememberLauncherForActivityResult(OpenDocument()) { if (it != null) onPick(it) }
    return {
        try {
            picker.launch(types)
        } catch (_: ActivityNotFoundException) { // many TVs
            Toast.makeText(context, R.string.no_picker, Toast.LENGTH_LONG).show()
        }
    }
}
