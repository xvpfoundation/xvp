package com.xvpfoundation.xvp.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.absolutePadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.XvpPlayer

/**
 * Holds the menu while [pages] has some. A tap beside it closes it, and the focus stays inside until then.
 *
 * @param direction of the texts. The menu itself is above its buttons, and these are at the right in every language
 */
@Composable
internal fun BoxScope.MenuPlace(
    pages: List<MenuPage>,
    onPages: (List<MenuPage>) -> Unit,
    direction: LayoutDirection,
    player: XvpPlayer,
    state: PlayerState,
    timeline: TimelineState,
    settings: List<PlayerSetting>,
    colors: PlayerColors,
    size: ControlsSize,
    focus: PlayerFocus,
    margins: Margins,
) {
    val isOpen by rememberUpdatedState(pages.isNotEmpty())
    val opener = if (pages.firstOrNull() == MenuPage.Subtitles) focus.subtitles else focus.settings
    if (pages.isNotEmpty()) RestoredFocus(opener, focus)
    AnimatedContent(
        targetState = pages,
        modifier = Modifier.matchParentSize(),
        transitionSpec = {
            fadeIn(tween(ComeMillis)) + scaleIn(tween(ComeMillis), 0.95f, TransformOrigin(1f, 1f)) togetherWith
                fadeOut(tween(ComeMillis))
        },
        contentKey = { it.isNotEmpty() },
    ) { open ->
        if (open.isEmpty()) return@AnimatedContent
        Box(
            Modifier.pointerInput(Unit) { detectTapGestures { onPages(emptyList()) } }
                .focusProperties { onExit = { if (isOpen) cancelFocusChange() } }
                .focusGroup()
                .onKeyEvent {
                    if (it.key != Key.Escape) return@onKeyEvent false
                    if (it.type == KeyEventType.KeyDown) onPages(open.dropLast(1))
                    true
                },
            contentAlignment = Alignment.BottomEnd,
        ) {
            // On a small player it takes all of the height, otherwise the buttons under it stay in view.
            val isLow = size == ControlsSize.Tiny || size == ControlsSize.Small
            val side = if (isLow) 8.dp else size.side - 12.dp
            val bottom = if (isLow) 8.dp else size.bar
            CompositionLocalProvider(LocalLayoutDirection provides direction) {
                PlayerMenu(
                    pages = open,
                    onPages = onPages,
                    player = player,
                    state = state,
                    chapter = timeline.chapter,
                    settings = settings,
                    colors = colors,
                    size = size,
                    modifier = Modifier.marginPadding(margins).absolutePadding(8.dp, 8.dp + size.edge, side, bottom),
                )
            }
        }
    }
}
