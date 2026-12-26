package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.time.Duration

/** The large buttons, where the thumbs are. */
@Composable
internal fun CenterButtons(
    player: XvpPlayer,
    state: PlayerState,
    timeline: TimelineState,
    input: PlayerInput,
    colors: PlayerColors,
    size: ControlsSize,
    focus: PlayerFocus,
    modifier: Modifier = Modifier,
) {
    val hasQueue = state.queue.items.size > 1 && state.ad == null && size != ControlsSize.Tiny
    val canSeek = timeline.canScrub && input.seekStep > Duration.ZERO && size != ControlsSize.Tiny
    Row(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(if (hasQueue && size == ControlsSize.Small) 12.dp else size.gap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (hasQueue) PreviousButton(player, colors)
        if (canSeek) SeekButton(-input.seekStep, colors, size.seek, { player.seekBy(-input.seekStep) })
        PlayButton(state, colors, size.play, player::togglePlay, Modifier.focusPlace(focus.first))
        if (canSeek) {
            val hasMore = !timeline.isAtLiveEdge
            SeekButton(input.seekStep, colors, size.seek, { player.seekBy(input.seekStep) }, enabled = hasMore)
        }
        if (hasQueue) NextButton(player, state, colors)
    }
}

@Composable
internal fun PreviousButton(player: XvpPlayer, colors: PlayerColors) {
    PlayerButton(R.drawable.xvp_previous, stringResource(R.string.xvp_previous), player::previous, colors = colors)
}

/** It stays there after the last item, so that nothing else moves. */
@Composable
internal fun NextButton(player: XvpPlayer, state: PlayerState, colors: PlayerColors) {
    PlayerButton(
        icon = R.drawable.xvp_next,
        label = stringResource(R.string.xvp_next),
        onClick = player::next,
        enabled = state.queue.next != null,
        colors = colors,
    )
}
