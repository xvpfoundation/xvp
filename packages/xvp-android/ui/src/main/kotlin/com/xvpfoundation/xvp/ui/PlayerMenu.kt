package com.xvpfoundation.xvp.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xvpfoundation.xvp.Chapter
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.XvpPlayer

/**
 * The menu, inside of the player. A dialog or a popup would be a window of its own, and Android shows its bars again in
 * the full screen when one opens.
 *
 * @param pages the open page at the end, and before it where "back" leads to
 */
@Composable
internal fun PlayerMenu(
    pages: List<MenuPage>,
    onPages: (List<MenuPage>) -> Unit,
    player: XvpPlayer,
    state: PlayerState,
    chapter: Chapter?,
    settings: List<PlayerSetting>,
    colors: PlayerColors,
    size: ControlsSize,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val spoken = LocalSpokenSubtitles.current
    val choices =
        remember(context, player, state, chapter, settings, spoken) {
            MenuChoices(context, player, state, chapter, settings, spoken)
        }
    AnimatedContent(
        targetState = pages,
        modifier =
            modifier
                .widthIn(max = if (size == ControlsSize.Tv) 400.dp else 300.dp)
                .clip(MenuShape)
                .background(MenuColor)
                .border(1.dp, colors.content.copy(alpha = 0.1f), MenuShape)
                .pointerInput(Unit) { awaitEachGesture { awaitFirstDown().consume() } }, // or the menu would close
        transitionSpec = { fadeIn(tween(150, 50)) togetherWith fadeOut(tween(80)) using SizeTransform() },
        contentAlignment = Alignment.BottomEnd,
    ) { open ->
        val page = open.last()
        val title = stringResource(page.title)
        Column(Modifier.semantics { paneTitle = title }) {
            MenuTitle(title, colors, size, onBack = { onPages(open.dropLast(1)) }.takeIf { open.size > 1 })
            val lines = remember(choices, page) { choices.of(page) }
            MenuList(lines, first = lines.indexOfFirst { it.isSelected == true }.coerceAtLeast(0)) { it, modifier ->
                MenuRow(it, colors, size, modifier) {
                    onPages(if (it.page == null) emptyList() else open + it.page)
                    it.choose()
                }
            }
        }
    }
}

@Composable
private fun MenuTitle(title: String, colors: PlayerColors, size: ControlsSize, onBack: (() -> Unit)?) {
    Row(
        Modifier.fillMaxWidth().defaultMinSize(minHeight = 48.dp).padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (onBack != null) {
            PlayerButton(R.drawable.xvp_back, stringResource(R.string.xvp_back), onBack, colors = colors)
        }
        PlayerText(
            text = title,
            color = colors.content,
            size = size.menuText,
            modifier = Modifier.padding(horizontal = if (onBack == null) 14.dp else 2.dp).semantics { heading() },
            weight = FontWeight.Bold,
        )
    }
}

/** @param first the line to begin with. It gets the focus, if the viewer has keys and no finger */
@Composable
private fun MenuList(items: List<Choice>, first: Int, line: @Composable (Choice, Modifier) -> Unit) {
    val focus = remember { FocusPlace() }
    LazyColumn(
        state = rememberLazyListState(initialFirstVisibleItemIndex = first),
        contentPadding = PaddingValues(bottom = 6.dp),
    ) {
        itemsIndexed(items) { at, item ->
            line(item, if (at == first) Modifier.focusPlace(focus) else Modifier)
        }
    }
    LaunchedEffect(focus) { focus.take() }
}

@Composable
private fun MenuRow(
    choice: Choice,
    colors: PlayerColors,
    size: ControlsSize,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val interactions = remember { MutableInteractionSource() }
    val isFocused by interactions.collectIsFocusedAsState()
    val color = if (isFocused) colors.onAccent else colors.content
    val indication = remember(colors) { PlayerIndication(colors, corner = 8.dp) }
    Row(
        modifier
            .fillMaxWidth()
            .padding(horizontal = 6.dp)
            .then(
                if (choice.isSelected == null)
                    Modifier.clickable(interactions, indication, role = Role.Button, onClick = onClick)
                else
                    Modifier.selectable(
                        selected = choice.isSelected,
                        interactionSource = interactions,
                        indication = indication,
                        role = Role.RadioButton,
                        onClick = onClick,
                    )
            )
            .defaultMinSize(minHeight = if (size == ControlsSize.Tv) 56.dp else 48.dp)
            .padding(horizontal = 12.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (choice.icon == null) Spacer(Modifier.size(IconSize)) else PlayerIcon(choice.icon, color, IconSize)
        PlayerText(choice.text, color, size.menuText, Modifier.weight(1f), maxLines = 2)
        if (choice.detail != null) {
            PlayerText(
                text = choice.detail,
                color = color.copy(alpha = 0.7f),
                size = size.text,
                modifier = Modifier.widthIn(max = DetailWidth),
                align = TextAlign.End,
                maxLines = 2,
            )
        }
    }
}

private val ControlsSize.menuText: TextUnit
    get() = if (this == ControlsSize.Tv) 20.sp else 15.sp

private val MenuShape = RoundedCornerShape(14.dp)
private val MenuColor = Color(0xFF1C1C1C) // the buttons under it would shine through
private val IconSize = 20.dp
private val DetailWidth = 120.dp
