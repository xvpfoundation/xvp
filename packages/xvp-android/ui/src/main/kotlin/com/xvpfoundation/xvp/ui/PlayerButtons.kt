package com.xvpfoundation.xvp.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerState
import kotlin.time.Duration

/** @param label what it does next. It is only heard */
@Composable
internal fun RoundButton(
    label: String,
    colors: PlayerColors,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    size: Dp = 48.dp,
    enabled: Boolean = true,
    content: @Composable (color: Color) -> Unit,
) {
    val interactions = remember { MutableInteractionSource() }
    val isFocused by interactions.collectIsFocusedAsState()
    Box(
        modifier
            .size(size)
            .alpha(if (enabled) 1f else 0.4f)
            .clickable(interactions, remember(colors) { PlayerIndication(colors) }, enabled, role = Role.Button) {
                onClick()
            }
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        content(if (isFocused) colors.onAccent else colors.content)
    }
}

@Composable
internal fun PlayerIcon(@DrawableRes icon: Int, color: Color, size: Dp, modifier: Modifier = Modifier) {
    Image(
        painter = painterResource(icon),
        contentDescription = null, // the button has it
        modifier = modifier.size(size),
        colorFilter = ColorFilter.tint(color),
    )
}

/** Plays, pauses or starts over. */
@Composable
internal fun PlayButton(
    state: PlayerState,
    colors: PlayerColors,
    size: Dp,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val (icon, label) =
        when {
            state.canPause -> R.drawable.xvp_pause to R.string.xvp_pause
            state.status == PlaybackStatus.Ended -> R.drawable.xvp_replay to R.string.xvp_replay
            else -> R.drawable.xvp_play to R.string.xvp_play
        }
    RoundButton(stringResource(label), colors, onClick, modifier, size) { color ->
        AnimatedContent(
            targetState = icon,
            transitionSpec = {
                (scaleIn(tween(160), 0.6f) + fadeIn(tween(160))) togetherWith
                    (scaleOut(tween(120), 0.6f) + fadeOut(tween(120)))
            },
        ) {
            PlayerIcon(it, color, size * 0.6f)
        }
    }
}

/** Goes [offset] forward, or back if it is negative. The arrow has the number of seconds in it. */
@Composable
internal fun SeekButton(
    offset: Duration,
    colors: PlayerColors,
    size: Dp,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    val seconds = offset.absoluteValue.inWholeSeconds.toInt()
    val label = if (offset.isNegative()) R.plurals.xvp_seek_back else R.plurals.xvp_seek_forward
    RoundButton(pluralStringResource(label, seconds, seconds), colors, onClick, modifier, size, enabled) {
        SeekIcon(offset, it, size * 0.66f)
    }
}

@Composable
internal fun SeekIcon(offset: Duration, color: Color, size: Dp) {
    Box(contentAlignment = Alignment.Center) {
        PlayerIcon(if (offset.isNegative()) R.drawable.xvp_seek_back else R.drawable.xvp_seek_forward, color, size)
        PlayerText(
            text = String.format(currentLocale(), "%d", offset.absoluteValue.inWholeSeconds),
            color = color,
            size = with(LocalDensity.current) { (size * 0.3f).toSp() }, // it is a part of the icon
            modifier = Modifier.padding(top = size * 0.08f), // the circle lies a little lower than the icon
            weight = FontWeight.Bold,
        )
    }
}

/** A button with words, for what the viewer may want to do right now. */
@Composable
internal fun PillButton(
    text: String,
    colors: PlayerColors,
    size: TextUnit,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable (color: Color) -> Unit = {},
) {
    val interactions = remember { MutableInteractionSource() }
    val isFocused by interactions.collectIsFocusedAsState()
    val color = if (isFocused) colors.onAccent else colors.content
    Row(
        modifier
            .defaultMinSize(minHeight = 40.dp)
            .background(Color.Black.copy(alpha = 0.6f), CircleShape)
            .border(1.dp, colors.content.copy(alpha = 0.25f), CircleShape)
            .clickable(interactions, remember(colors) { PlayerIndication(colors) }, role = Role.Button) { onClick() }
            .padding(horizontal = 18.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        content(color)
        PlayerText(text, color, size, weight = FontWeight.SemiBold)
    }
}
