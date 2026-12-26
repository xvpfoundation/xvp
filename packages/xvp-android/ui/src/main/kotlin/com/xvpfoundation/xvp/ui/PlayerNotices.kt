package com.xvpfoundation.xvp.ui

import androidx.annotation.StringRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.Marker
import com.xvpfoundation.xvp.MarkerKind
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay

/**
 * A ring that turns while the viewer waits. It comes late, because most waiting is over before one notices it.
 *
 * @param hasWords whether there is room to say why it takes so long
 */
@Composable
internal fun WaitingRing(
    state: PlayerState,
    colors: PlayerColors,
    size: ControlsSize,
    hasWords: Boolean,
    modifier: Modifier = Modifier,
) {
    var isLate by remember { mutableStateOf(false) }
    LaunchedEffect(state.isWaiting) {
        if (state.isWaiting) delay(RingDelay)
        isLate = state.isWaiting
    }
    AnimatedVisibility(isLate && state.isWaiting, modifier, enter = fadeIn(tween(200)), exit = fadeOut(tween(150))) {
        Box(contentAlignment = Alignment.Center) {
            Ring(colors.accent, size.play + RingEdge)
            if (hasWords && state.status is PlaybackStatus.Reconnecting) {
                ConnectingText(colors, size, Modifier.offset(y = size.play / 2 + 24.dp))
            }
        }
    }
}

@Composable
internal fun ConnectingText(colors: PlayerColors, size: ControlsSize, modifier: Modifier = Modifier) {
    PlayerText(
        text = stringResource(R.string.xvp_connecting),
        color = colors.content,
        size = size.text,
        modifier = modifier.semantics { liveRegion = LiveRegionMode.Polite },
        align = TextAlign.Center,
        hasShadow = true,
    )
}

@Composable
private fun Ring(color: Color, diameter: Dp) {
    val loading = stringResource(R.string.xvp_loading)
    val turning = rememberInfiniteTransition(label = "ring")
    val angle by turning.animateFloat(0f, 360f, infiniteRepeatable(tween(1100, easing = LinearEasing)), "angle")
    val length by turning.animateFloat(40f, 220f, infiniteRepeatable(tween(900), RepeatMode.Reverse), "length")
    Spacer(
        Modifier.size(diameter)
            .semantics {
                contentDescription = loading
                progressBarRangeInfo = ProgressBarRangeInfo.Indeterminate
            }
            .drawWithCache {
                val stroke = Stroke(3.dp.toPx(), cap = StrokeCap.Round)
                val edge = Stroke(5.dp.toPx(), cap = StrokeCap.Round) // for a bright picture
                val corner = Offset(edge.width / 2, edge.width / 2)
                val ring = Size(size.width - edge.width, size.height - edge.width)
                onDrawBehind {
                    drawArc(Color.Black, angle - 90, length, useCenter = false, corner, ring, alpha = 0.2f, edge)
                    drawArc(color, angle - 90, length, useCenter = false, corner, ring, style = stroke)
                }
            }
    )
}

/** What went wrong, and what to do about it. */
@Composable
internal fun ErrorNotice(
    error: XvpException,
    player: XvpPlayer,
    colors: PlayerColors,
    size: ControlsSize,
    focus: PlayerFocus,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier.padding(horizontal = 24.dp),
        verticalArrangement = Arrangement.spacedBy(if (size == ControlsSize.Small) 6.dp else 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        // The smallest player has room for one of the two, and the button says that something went wrong.
        if (size != ControlsSize.Tiny || !error.canRetry) {
            LimitedFontScale {
                PlayerText(
                    text = error.userMessage(LocalContext.current),
                    color = colors.content,
                    size = size.title,
                    modifier = Modifier.widthIn(max = 480.dp).semantics { liveRegion = LiveRegionMode.Polite },
                    align = TextAlign.Center,
                    maxLines = if (size == ControlsSize.Large || size == ControlsSize.Tv) 4 else 2,
                )
            }
        }
        if (error.canRetry) {
            val place = Modifier.focusPlace(focus.first)
            PillButton(stringResource(R.string.xvp_try_again), colors, size.text, player::play, place)
        }
    }
}

/** Whether to say now that nothing here plays the sound of the film. Once is enough. */
@Composable
internal fun rememberIsMute(state: PlayerState): Boolean {
    val hasLostSound = state.tracks.audio.isEmpty() && state.tracks.unsupported.any { it is Track.Audio }
    val isMute = hasLostSound && state.isReady && state.ad == null
    var isNew by remember(state.media?.id) { mutableStateOf(true) }
    if (isMute && isNew) LaunchedEffect(Unit) {
        delay(NoticeTime)
        isNew = false
    }
    return isMute && isNew
}

@Composable
internal fun BoxScope.MuteNotice(isVisible: Boolean, colors: PlayerColors, size: ControlsSize) {
    AnimatedVisibility(
        visible = isVisible,
        modifier = Modifier.align(Alignment.TopCenter).padding(horizontal = size.side).padding(top = size.signEdge),
        enter = fadeIn(tween(ComeMillis)),
        exit = fadeOut(tween(GoMillis)),
    ) {
        val text = stringResource(R.string.xvp_no_sound)
        val spoken = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
        // The buttons in the middle are right under it, and the smallest player has no room for a sentence.
        Sign {
            if (size == ControlsSize.Tiny) {
                Box(spoken.semantics { contentDescription = text }) {
                    PlayerIcon(R.drawable.xvp_unmute, colors.content, 20.dp)
                }
            } else {
                PlayerIcon(R.drawable.xvp_unmute, colors.content, 20.dp)
                LimitedFontScale { PlayerText(text, colors.content, size.text, spoken, maxLines = 2) }
            }
        }
    }
}

/** An offer to leave an ad, or a part of the film that many viewers skip. */
internal class Offer(@param:StringRes val text: Int, val isForAd: Boolean = false, val accept: (XvpPlayer) -> Unit)

/**
 * What there is to skip now. Null for nothing.
 *
 * An offer for an ad stays. One for a part of the film goes after a while, and comes back with the controls.
 */
@Composable
internal fun rememberOffer(state: PlayerState, timeline: TimelineState, controls: ControlsState): Offer? {
    val marker = timeline.marker
    var isNew by remember(marker) { mutableStateOf(marker != null) }
    // Not while the viewer has paused, because the film still waits at this place then.
    if (isNew && state.isPlaying) LaunchedEffect(marker) {
        delay(OfferTime)
        isNew = false
    }
    return when {
        state.ad != null -> if (state.ad?.canSkip == true) SkipAd else null
        marker == null || !state.isReady || timeline.isScrubbing -> null
        isNew || controls.isVisible -> remember(marker) { marker.asOffer() }
        else -> null
    }
}

private val SkipAd = Offer(R.string.xvp_skip_ad, isForAd = true, XvpPlayer::skipAd)

/** Null for a kind that this release does not know. */
private fun Marker.asOffer(): Offer? {
    val text =
        when (kind) {
            MarkerKind.Intro -> R.string.xvp_skip_intro
            MarkerKind.Recap -> R.string.xvp_skip_recap
            MarkerKind.Credits -> R.string.xvp_skip_credits
            else -> return null
        }
    return Offer(text) { player ->
        val endOfMedia = player.progress().range.endInclusive
        val end = end?.takeIf { it < endOfMedia }
        when {
            end != null -> player.seekTo(end)
            player.state.value.queue.next != null -> player.next() // nothing comes after the credits
            else -> player.seekTo(endOfMedia)
        }
    }
}

/** So much wider than the button is the ring. */
internal val RingEdge = 8.dp
private val RingDelay = 400.milliseconds
private val OfferTime = 10.seconds
private val NoticeTime = 6.seconds
