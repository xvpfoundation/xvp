package com.xvpfoundation.xvp.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlin.time.Duration

/** How far a tap or a key went through the film. It is only seen: who hears the screen uses the buttons. */
@Composable
internal fun BoxScope.SeekSigns(feedback: Feedback, colors: PlayerColors, size: ControlsSize) {
    AnimatedContent(
        targetState = feedback.seek,
        modifier = Modifier.matchParentSize(),
        transitionSpec = { fadeIn(tween(80)) togetherWith fadeOut(tween(250)) },
        contentKey = { it?.isNegative() }, // more of the same only changes the number
    ) { offset ->
        if (offset != null) SeekSign(offset, colors, size)
    }
}

/** Volume, brightness and speed, while a gesture or a key changes them. */
@Composable
internal fun BoxScope.LevelSigns(feedback: Feedback, colors: PlayerColors, size: ControlsSize) {
    AnimatedContent(
        targetState = feedback.level ?: feedback.speed,
        modifier = Modifier.align(Alignment.TopCenter).padding(top = size.signEdge),
        transitionSpec = { fadeIn(tween(80)) togetherWith fadeOut(tween(250)) using null },
        contentKey = { it?.javaClass },
    ) { sign ->
        when (sign) {
            is Feedback.Level -> LevelSign(sign, feedback, colors)
            is Float -> SpeedSign(sign, colors, size)
        }
    }
}

/** A light on the side that was tapped, with how far it went in all. */
@Composable
private fun SeekSign(offset: Duration, colors: PlayerColors, size: ControlsSize) {
    val isBack = offset.isNegative()
    Box(contentAlignment = if (isBack) Alignment.CenterStart else Alignment.CenterEnd) {
        Box(
            Modifier.fillMaxHeight().fillMaxWidth(0.38f).drawBehind {
                // A part of a large circle that lies beside the player.
                val width = this.size.width * 2
                val height = this.size.height * 1.6f
                val left = if (isBack) -this.size.width else 0f
                val oval = Offset(left, (this.size.height - height) / 2)
                drawOval(colors.content, oval, Size(width, height), alpha = 0.14f)
            },
            contentAlignment = Alignment.Center,
        ) {
            SeekIcon(offset, colors.content, if (size == ControlsSize.Small) 48.dp else 64.dp)
        }
    }
}

@Composable
private fun LevelSign(level: Feedback.Level, feedback: Feedback, colors: PlayerColors) {
    Sign {
        PlayerIcon(level.icon, colors.content, 20.dp)
        Spacer(
            Modifier.width(96.dp)
                .height(4.dp)
                .clip(CircleShape)
                .background(colors.content.copy(alpha = 0.3f))
                .drawBehind { drawRect(colors.content, size = Size(size.width * feedback.levelValue, size.height)) }
        )
    }
}

@Composable
private fun SpeedSign(speed: Float, colors: PlayerColors, size: ControlsSize) {
    Sign {
        PlayerText(speed.asSpeed(LocalContext.current, currentLocale()), colors.content, size.text)
        PlayerIcon(R.drawable.xvp_speed, colors.content, 20.dp)
    }
}

/** Something short at the top of the picture. */
@Composable
internal fun Sign(content: @Composable () -> Unit) {
    Row(
        Modifier.background(Color.Black.copy(alpha = 0.6f), CircleShape).padding(horizontal = 16.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        content()
    }
}
