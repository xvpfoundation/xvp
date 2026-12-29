package com.xvpfoundation.xvp.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.XvpPlayer

/** Timeline, times and the small buttons. On a TV the buttons are under the timeline, where "down" finds them. */
@Composable
internal fun ControlBar(
    player: XvpPlayer,
    state: PlayerState,
    timeline: TimelineState,
    input: PlayerInput,
    colors: PlayerColors,
    size: ControlsSize,
    focus: PlayerFocus,
    isFullscreen: Boolean,
    onFullscreenClick: (() -> Unit)?,
    onMenu: (List<MenuPage>) -> Unit,
    modifier: Modifier = Modifier,
    actions: @Composable RowScope.() -> Unit,
) {
    val isTv = size == ControlsSize.Tv
    val line: @Composable () -> Unit = {
        Timeline(
            state = timeline,
            colors = colors,
            step = input.seekStep,
            modifier = Modifier.padding(horizontal = size.side - Inset).focusPlace(focus.timeline),
        )
    }
    Column(
        modifier
            .fillMaxWidth()
            .pointerInput(Unit) { awaitEachGesture { awaitFirstDown().consume() } } // a finger between two buttons
            .padding(bottom = size.edge),
        // The line itself is thin, so the buttons can come close to it.
        verticalArrangement = Arrangement.spacedBy(if (isTv) 0.dp else (-12).dp),
    ) {
        if (isTv) line()
        if (size != ControlsSize.Tiny) {
            // While a finger is on the timeline, the small picture is here.
            val alpha = animateFloatAsState(if (timeline.isScrubbing) 0f else 1f)
            Row(
                Modifier.graphicsLayer { this.alpha = alpha.value }
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .padding(start = size.side, end = size.side - 12.dp)
                    // From the timeline to what one wants most, and not to what is nearest to its middle.
                    .focusProperties {
                        onEnter = { if (requestedFocusDirection == FocusDirection.Down) focus.play.takeNow() }
                    }
                    .focusGroup(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (isTv) TransportButtons(player, state, colors, size, focus)
                TimeRow(
                    player = player,
                    state = state,
                    timeline = timeline,
                    colors = colors,
                    size = size,
                    onChapters = { onMenu(listOf(MenuPage.Chapters)) },
                    modifier = Modifier.weight(1f),
                )
                SmallButtons(player, state, colors, focus, onMenu)
                actions()
                if (onFullscreenClick != null) FullscreenButton(isFullscreen, colors, onFullscreenClick)
            }
        }
        if (!isTv) line()
    }
}

/** What is in the middle of the picture on other devices. */
@Composable
private fun TransportButtons(
    player: XvpPlayer,
    state: PlayerState,
    colors: PlayerColors,
    size: ControlsSize,
    focus: PlayerFocus,
) {
    Row(Modifier.padding(end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
        val hasQueue = state.queue.items.size > 1 && state.ad == null
        if (hasQueue) PreviousButton(player, colors)
        // An error has a button of its own that helps more.
        val isFirst = state.error?.canRetry != true
        val modifier = if (isFirst) Modifier.focusPlace(focus.first) else Modifier
        PlayButton(state, colors, size.play, player::togglePlay, modifier.focusPlace(focus.play))
        if (hasQueue) NextButton(player, state, colors)
    }
}

@Composable
private fun SmallButtons(
    player: XvpPlayer,
    state: PlayerState,
    colors: PlayerColors,
    focus: PlayerFocus,
    onMenu: (List<MenuPage>) -> Unit,
) {
    val pages = state.menuPages(LocalSpokenSubtitles.current != null)
    if (state.isMuted) {
        val label = stringResource(R.string.xvp_unmute)
        PlayerButton(R.drawable.xvp_unmute, label, { player.setMuted(false) }, colors = colors)
    }
    if (MenuPage.Subtitles in pages) {
        MenuButton(MenuPage.Subtitles, colors, { onMenu(listOf(it)) }, Modifier.focusPlace(focus.subtitles))
    }
    if (pages.any { it != MenuPage.Subtitles }) {
        MenuButton(MenuPage.All, colors, { onMenu(listOf(it)) }, Modifier.focusPlace(focus.settings))
    }
}

@Composable
private fun MenuButton(page: MenuPage, colors: PlayerColors, onClick: (MenuPage) -> Unit, modifier: Modifier) {
    PlayerButton(page.icon, stringResource(page.title), { onClick(page) }, modifier, colors = colors)
}

@Composable
private fun FullscreenButton(isFullscreen: Boolean, colors: PlayerColors, onClick: () -> Unit) {
    PlayerButton(
        icon = if (isFullscreen) R.drawable.xvp_exit_fullscreen else R.drawable.xvp_enter_fullscreen,
        label = stringResource(if (isFullscreen) R.string.xvp_exit_fullscreen else R.string.xvp_enter_fullscreen),
        onClick = onClick,
        colors = colors,
    )
}
