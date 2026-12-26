package com.xvpfoundation.xvp.android

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides.Companion.Bottom
import androidx.compose.foundation.layout.WindowInsetsSides.Companion.End
import androidx.compose.foundation.layout.WindowInsetsSides.Companion.Horizontal
import androidx.compose.foundation.layout.WindowInsetsSides.Companion.Top
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xvpfoundation.xvp.AccessProblem
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.MediaInspector
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.SubtitleFile
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.downloads.Downloads
import com.xvpfoundation.xvp.session.PlaybackSession
import com.xvpfoundation.xvp.ui.VideoPlayer
import com.xvpfoundation.xvp.ui.pictureInPictureSource
import com.xvpfoundation.xvp.ui.rememberPictureInPictureState
import com.xvpfoundation.xvp.ui.retainXvpPlayer
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * What plays, with its details below or beside it. In the full screen, on a TV, and on a phone that lies on its side
 * there is only the video.
 *
 * @param opened one item, several, or a playlist
 */
@Composable
fun PlayerScreen(
    opened: List<Media>,
    library: Library,
    downloads: Downloads,
    onClose: () -> Unit,
    newPlayer: (Context) -> XvpPlayer,
) {
    val player = retainXvpPlayer(itemsOf(opened, downloads.loader), playing = true, create = newPlayer)
    LaunchedEffect(player, opened) {
        player.state.first { it.isReady } // what never plays is not worth to be remembered
        library.add(opened)
        player.state.collect(library::learn)
    }
    AskForLocalNetwork(player)
    // Not where the button is: who turns the phone in the picker comes back to a screen without it.
    val scope = rememberCoroutineScope()
    val addSubtitles = rememberFilePicker(SubtitleTypes) { file ->
        scope.launch {
            val subtitles = SubtitleFile(file.toString(), label = library.nameOf(file))
            player.state.first { it.media != null } // the process can have ended behind the picker
            player.addSubtitles(subtitles)
        }
    }

    var playsOn by rememberSaveable { mutableStateOf(false) }
    val context = LocalContext.current
    // For the buttons of headphones, and for the lock screen while the sound plays on. It ends with the player.
    val session = retain(player) { PlaybackSession(context, player, playsOn, icon = R.drawable.xvp_mark) }
    SideEffect { session.playsInBackground = playsOn }
    val pip = rememberPictureInPictureState(player, entersOnLeave = !playsOn)
    val fullscreen = rememberFullscreenState(player, isSmall = pip.isActive)

    AppTheme(isDark = true) {
        VideoAndDetails(
            fullscreen.isOn,
            Modifier.fillMaxSize()
                .background(LocalPalette.current.canvas)
                .then(if (fullscreen.isOn) Modifier else Modifier.windowInsetsPadding(Edges.only(Horizontal + Top))),
            video = {
                VideoPlayer(
                    player,
                    Modifier.pictureInPictureSource(pip).focusRequester(fullscreen.video),
                    controls = { Controls(player, it, fullscreen, pip, onClose) },
                )
            },
            details = {
                if (fullscreen.showsDetails && !pip.isActive) {
                    // In the full screen the camera can be in the way. The list scrolls out from under the bar below.
                    Details(player, Modifier.windowInsetsPadding(Edges.only(End + Top)), Edges.only(Bottom)) {
                        Title(player, onClose = if (fullscreen.isOn) fullscreen::closeDetails else null)
                        Choices(playsOn, onPlaysOn = { playsOn = it }, addSubtitles) { DownloadButton(player, downloads) }
                    }
                }
            },
        )
    }
}

private val Edges: WindowInsets
    @Composable get() = WindowInsets.safeDrawing

/**
 * What the player gets. Null until it is clear whether [opened] is a playlist: the player keeps what it has, and starts
 * with the first list.
 *
 * The channels of a playlist are not saved, because there can be thousands. They load again when the process has ended.
 *
 * @param loader that of the player, because a stream that is on the disk needs no network for this either
 */
@Composable
private fun itemsOf(opened: List<Media>, loader: MediaLoader): List<Media>? {
    val context = LocalContext.current
    var items by retain(opened) { mutableStateOf(opened.takeUnless { it.canBePlaylist }) }
    if (items == null) LaunchedEffect(opened) { items = MediaInspector(context, loader).playlistOf(opened) }
    return items
}

/** Since Android 17 the viewer has to allow a server at home. The SDK says so, and only the app can ask. */
@SuppressLint("InlinedApi") // the problem does not come on an older Android
@Composable
private fun AskForLocalNetwork(player: XvpPlayer) {
    val state by player.state.collectAsStateWithLifecycle()
    val error = state.error
    val question = rememberLauncherForActivityResult(RequestPermission()) { if (it) player.play() }
    if ((error as? XvpException.Blocked)?.problem == AccessProblem.LocalNetwork) {
        LaunchedEffect(error) { question.launch(Manifest.permission.ACCESS_LOCAL_NETWORK) }
    }
}
