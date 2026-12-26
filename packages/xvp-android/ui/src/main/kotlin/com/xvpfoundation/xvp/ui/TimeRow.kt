package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.Ad
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.XvpPlayer

/** Where playback is, in words: times and chapter, how far behind a live stream, or which ad this is. */
@Composable
internal fun TimeRow(
    player: XvpPlayer,
    state: PlayerState,
    timeline: TimelineState,
    colors: PlayerColors,
    size: ControlsSize,
    onChapters: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val isSmall = size == ControlsSize.Small // and has no room for these words under the ring
    LimitedFontScale {
        FittingRow(modifier) {
            val ad = state.ad
            when {
                isSmall && state.status is PlaybackStatus.Reconnecting -> ConnectingText(colors, size)
                ad != null -> AdLabel(ad, timeline, colors, size)
                timeline.isLive -> LivePlace(player, timeline, colors, size)
                state.isReady && timeline.length.isPositive() -> {
                    Clock(timeline, colors, size)
                    EndClock(timeline, colors, size)
                    ChapterButton(timeline, colors, size, onChapters)
                }
            }
        }
    }
}

/** Reads the time itself, so that nothing else is composed when it changes. */
@Composable
private fun Clock(timeline: TimelineState, colors: PlayerColors, size: ControlsSize) {
    PlayerText(timeline.timeText(LocalContext.current), colors.content, size.text)
}

@Composable
private fun EndClock(timeline: TimelineState, colors: PlayerColors, size: ControlsSize) {
    // The two are words of their own, because Arabic digits would turn the slash around.
    PlayerText(
        text = "/ ${timeline.length.asClock(currentLocale())}",
        color = colors.content.part(0.7f),
        size = size.text,
        modifier = Modifier.padding(start = 4.dp),
    )
}

@Composable
private fun ChapterButton(timeline: TimelineState, colors: PlayerColors, size: ControlsSize, onClick: () -> Unit) {
    val chapter = timeline.chapter ?: return
    Label(colors, onClick, Modifier.padding(start = 4.dp), stringResource(R.string.xvp_chapters)) { color ->
        PlayerText(chapter.title, color.part(0.85f), size.text)
    }
}

/** Says "live" at the edge of the stream. Further back it says how far, and is the way to the edge. */
@Composable
private fun LivePlace(player: XvpPlayer, timeline: TimelineState, colors: PlayerColors, size: ControlsSize) {
    if (timeline.isAtLiveEdge) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Dot(colors.live)
            PlayerText(stringResource(R.string.xvp_live), colors.content, size.text, weight = FontWeight.Bold)
        }
    } else {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Label(colors, player::seekToLive, Modifier.offset(x = -LabelPadding)) { color ->
                Dot(color.part(0.6f))
                PlayerText(stringResource(R.string.xvp_go_live), color, size.text, weight = FontWeight.Bold)
            }
            Clock(timeline, colors, size)
        }
    }
}

@Composable
internal fun AdLabel(ad: Ad, timeline: TimelineState, colors: PlayerColors, size: ControlsSize) {
    val name =
        if (ad.count == 1) stringResource(R.string.xvp_ad)
        else stringResource(R.string.xvp_ad_of, ad.index + 1, ad.count)
    val left = timeline.adTimeLeft
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        PlayerText(name, colors.content, size.text, weight = FontWeight.Bold)
        if (left != null) PlayerText(left.asClock(currentLocale()), colors.content.part(0.75f), size.text)
    }
}

@Composable
private fun Dot(color: Color) {
    Box(Modifier.size(8.dp).background(color, CircleShape))
}

/** Words that one can press. */
@Composable
private fun Label(
    colors: PlayerColors,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    onClickLabel: String? = null,
    content: @Composable RowScope.(color: Color) -> Unit,
) {
    val interactions = remember { MutableInteractionSource() }
    val isFocused by interactions.collectIsFocusedAsState()
    Row(
        modifier
            .defaultMinSize(minHeight = 48.dp)
            .clickable(
                interactionSource = interactions,
                indication = remember(colors) { PlayerIndication(colors, corner = 8.dp) },
                onClickLabel = onClickLabel,
                role = Role.Button,
                onClick = onClick,
            )
            .padding(horizontal = LabelPadding),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        content(if (isFocused) colors.onAccent else colors.content)
    }
}

/** Puts its children beside each other, as many as there is room for. The last one may be cut a little. */
@Composable
private fun FittingRow(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Layout(content, modifier) { measurables, constraints ->
        val placeables = mutableListOf<Placeable>()
        var room = constraints.maxWidth
        for (measurable in measurables) {
            val needed = measurable.maxIntrinsicWidth(constraints.maxHeight).coerceAtMost(ShortestCut.roundToPx())
            if (needed > room && placeables.isNotEmpty()) break
            placeables += measurable.measure(Constraints(maxWidth = room, maxHeight = constraints.maxHeight))
            room -= placeables.last().width
        }
        val height = constraints.constrainHeight(placeables.maxOfOrNull { it.height } ?: 0)
        layout(constraints.constrainWidth(constraints.maxWidth - room), height) {
            var x = 0
            for (placeable in placeables) {
                placeable.place(x, (height - placeable.height) / 2)
                x += placeable.width
            }
        }
    }
}

private val LabelPadding = 8.dp
private val ShortestCut = 96.dp
