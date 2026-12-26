@file:JvmName("VideoPosterKt")

package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xvpfoundation.xvp.XvpPlayer

/** The artwork of the item on black. It measures like [VideoPlayer]. */
@Composable
public fun VideoPoster(player: XvpPlayer, modifier: Modifier = Modifier) {
    val state by player.state.collectAsStateWithLifecycle()
    Box(modifier.videoShape { state.videoSize }.background(Color.Black)) {
        val artwork = state.metadata.artwork ?: return@Box
        Image(
            bitmap = remember(artwork) { artwork.asImageBitmap() },
            contentDescription = null, // the title says it all
            modifier = Modifier.fillMaxSize(),
            filterQuality = FilterQuality.Medium, // it can be a lot larger than the player
        )
    }
}
