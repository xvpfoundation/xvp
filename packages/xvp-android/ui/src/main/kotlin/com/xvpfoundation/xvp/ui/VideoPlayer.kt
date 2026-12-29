@file:JvmName("VideoPlayerKt")

package com.xvpfoundation.xvp.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.layout.ContentScale
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xvpfoundation.xvp.XvpPlayer

/**
 * Shows [player] with subtitles and controls.
 *
 * A side that the parent leaves open follows from the shape of the video, which is 16 to 9 until it is known. The
 * screen stays on while a video plays, but not for sound alone. In the small window of Picture in Picture it shows
 * only the video with its subtitles.
 *
 * To change the size, for example for the full screen, change the [modifier] of the same call. A second call is a
 * second place for the pictures, and moving there takes a moment.
 *
 * @param poster covers the video until its first picture is there, and stays for sound without pictures
 * @param subtitles what shows the words. They move up while the controls are visible
 * @param controls what lies on top. `{}` shows nothing. Controls of your own come and go with [togglesControls]
 */
@Composable
public fun VideoPlayer(
    player: XvpPlayer,
    modifier: Modifier = Modifier,
    contentScale: ContentScale = ContentScale.Fit,
    poster: @Composable BoxScope.() -> Unit = { VideoPoster(player, Modifier.matchParentSize()) },
    subtitles: @Composable BoxScope.() -> Unit = { VideoSubtitles(player, Modifier.matchParentSize()) },
    controls: @Composable BoxScope.(ControlsState) -> Unit = {
        PlayerControls(player, it, Modifier.matchParentSize())
    },
) {
    val state by player.state.collectAsStateWithLifecycle()
    val hasVideo = state.videoSize != null
    val frame = remember { VideoFrame() }
    val filled = animateFloatAsState(if (frame.isFilled) 1f else 0f, tween(FillMillis))
    val scale = remember(contentScale, filled) { FillingScale(contentScale, filled) }
    SideEffect { frame.contentScale = scale }
    Box(
        modifier
            .videoFrame(frame)
            .videoShape { state.videoSize }
            .clipToBounds()
            .background(Color.Black)
            .then(if (state.isPlaying && hasVideo) Modifier.keepScreenOn() else Modifier)
    ) {
        VideoSurface(player, Modifier.matchParentSize(), scale)
        // What plays before it is ready has followed by itself, and the last picture of the item before stays until then.
        // The poster goes slowly, so that a film does not begin with a jump. A SurfaceView cannot fade on every Android.
        AnimatedVisibility(
            visible = !hasVideo || !state.isReady && !state.isPlaying,
            modifier = Modifier.matchParentSize(),
            enter = EnterTransition.None,
            exit = fadeOut(tween(PosterMillis)),
        ) {
            Box(Modifier.fillMaxSize(), content = poster)
        }
        Spacer(Modifier.matchParentSize().drawBehind { frame.shade?.invoke(this) })
        CompositionLocalProvider(LocalSpokenSubtitles provides rememberSpokenSubtitles()) {
            subtitles()
            if (!isInPictureInPicture()) controls(rememberControlsState(player))
        }
    }
}

private const val PosterMillis = 250
private const val FillMillis = 200
