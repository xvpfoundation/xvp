@file:OptIn(InternalXvpApi::class)
@file:JvmName("VideoSurfaceKt")

package com.xvpfoundation.xvp.ui

import android.content.Context
import android.view.View
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalInspectionMode
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.VideoPlace
import com.xvpfoundation.xvp.VideoSurfaceView
import com.xvpfoundation.xvp.VideoTextureView
import com.xvpfoundation.xvp.XvpPlayer
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * The pictures of [player] and nothing else, black until the first one is there. It measures like [VideoPlayer].
 *
 * If a player is in several places, the newest one has its pictures.
 */
@Composable
public fun VideoSurface(
    player: XvpPlayer,
    modifier: Modifier = Modifier,
    contentScale: ContentScale = ContentScale.Fit,
) {
    Pictures(player, modifier, contentScale, { VideoSurfaceView(it, VideoPlace()) }, VideoSurfaceView::place)
}

/**
 * Like [VideoSurface], but a part of the UI: it can fade, turn and have any shape. It costs more battery, is less
 * exact, and shows no HDR and no protected video. Take it only for these effects.
 */
@Composable
public fun VideoTexture(
    player: XvpPlayer,
    modifier: Modifier = Modifier,
    contentScale: ContentScale = ContentScale.Fit,
) {
    Pictures(player, modifier, contentScale, { VideoTextureView(it, VideoPlace()) }, VideoTextureView::place)
}

@Composable
private fun <T : View> Pictures(
    player: XvpPlayer,
    modifier: Modifier,
    contentScale: ContentScale,
    create: (Context) -> T,
    placeOf: (T) -> VideoPlace,
) {
    val state by player.state.collectAsStateWithLifecycle()
    // It belongs to the view. A list gives the same view to one row after the other.
    var pictures: StateFlow<Boolean> by remember { mutableStateOf(MutableStateFlow(false)) }
    val hasPicture = pictures.collectAsState()
    Box(modifier.videoShape { state.videoSize }.clipToBounds().background(Color.Black)) {
        if (LocalInspectionMode.current) return@Box // a preview has no surfaces
        AndroidView(
            factory = create,
            modifier =
                Modifier.picture({ state.videoSize }, contentScale).drawWithContent {
                    drawContent()
                    if (!hasPicture.value) drawRect(Color.Black)
                },
            onReset = { placeOf(it).player = null }, // without this a list makes a new view for each row
            onRelease = { placeOf(it).player = null },
            update = {
                val place = placeOf(it)
                place.player = player
                pictures = place.hasPicture
            },
        )
    }
}
