@file:JvmName("PlayerControlsKt")

package com.xvpfoundation.xvp.ui

import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.FastOutLinearInEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.absolutePadding
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.XvpPlayer

/**
 * The controls of XVP: play, skip, timeline, live, chapters, languages, qualities, speed, ads and errors.
 *
 * They work with fingers, a mouse, a keyboard, a remote control and TalkBack, and need no theme. They fill the player.
 * Buttons and timeline run from left to right in every language, texts in their own direction. On a TV they take the
 * focus when they fill the window, and it begins on the button that plays and pauses.
 *
 * @param windowInsets what words and buttons stay away from, where the player is at the edge of its window and no
 *   parent has taken care of it. The shade behind them still goes to the edges
 * @param onFullscreenClick what the button for the full screen does, and a finger that goes down there. Null shows no
 *   button
 * @param settings lines of the app at the end of the settings
 * @param navigation the way out of the player, in front of the title. A [PlayerButton] fits. A TV needs none, because
 *   the remote control has a key for it
 * @param title what is playing. `{}` if your app shows it itself
 * @param actions more buttons at the end of the bar, such as [PlayerButton]
 */
@Composable
public fun PlayerControls(
    player: XvpPlayer,
    state: ControlsState,
    modifier: Modifier = Modifier,
    input: PlayerInput = PlayerInput(),
    colors: PlayerColors = PlayerColors(),
    windowInsets: WindowInsets = WindowInsets.systemBars.union(WindowInsets.displayCutout),
    onFullscreenClick: (() -> Unit)? = null,
    settings: List<PlayerSetting> = emptyList(),
    navigation: @Composable () -> Unit = {},
    title: @Composable () -> Unit = { PlayerTitle(player, colors = colors) },
    actions: @Composable RowScope.() -> Unit = {},
) {
    val playback by player.state.collectAsStateWithLifecycle()
    val timeline = rememberTimelineState(player)
    val margins = rememberMargins(windowInsets)
    val scope = rememberCoroutineScope()
    val feedback = remember(player) { Feedback(scope) }
    val focus = remember { PlayerFocus() }
    val offer = rememberOffer(playback, timeline, state)
    val isMute = rememberIsMute(playback)
    val isTv = isTv()
    val inputMode = LocalInputModeManager.current
    val isEmpty = playback.status == PlaybackStatus.Idle
    val isVisible = state.isVisible && !isEmpty
    var isFullscreen by remember { mutableStateOf(false) }
    // The open page is the last one. The ones before are where "back" leads to.
    var menu by remember(player) { mutableStateOf(emptyList<MenuPage>()) }
    val pages = playback.menuPages(LocalSpokenSubtitles.current != null)
    // An ad has nothing to choose, and the next item may have other languages or none.
    val hasNoMenu =
        !isVisible || pages.isEmpty() || menu.any {
            when (it) {
                MenuPage.All -> false
                MenuPage.Delay -> playback.tracks.currentSubtitles?.isForced != false
                else -> it !in pages
            }
        }

    LaunchedEffect(hasNoMenu) { if (hasNoMenu) menu = emptyList() }
    if (menu.isNotEmpty() || timeline.isScrubbing) LaunchedEffect(state) { state.hold() }
    FocusEffects(focus, isVisible, offer, hasError = playback.error != null, isTv, isFullscreen)
    if (LocalOnBackPressedDispatcherOwner.current != null) {
        // The first press takes the controls away, the second one leaves.
        BackHandler(isTv && focus.isInside && isVisible && state.canHide) { state.hide() }
        BackHandler(menu.isNotEmpty()) { menu = menu.dropLast(1) }
    }

    val direction = LocalLayoutDirection.current
    BoxWithConstraints(
        modifier
            .fillMaxSize()
            .onFullscreen { isFullscreen = it }
            .spokenControls(player, state, timeline, input)
            .playerKeys(player, state, timeline, input, feedback, focus, isTv, onFullscreenClick)
            .focusHome(
                focus,
                // Who comes with a key has to see where that was. A finger already knows.
                onEnter = { if (inputMode.inputMode == InputMode.Keyboard) state.show() },
                onLeave = timeline::finish, // the end of a key that is held goes elsewhere
            )
            .playerGestures(player, state, timeline, input, feedback, focus, isFullscreen, onFullscreenClick)
            .pinchToFill(isFullscreen)
    ) {
        val size by rememberSize(maxWidth, maxHeight, margins, isTv)
        val isTvSize = size == ControlsSize.Tv
        val isSmall = size == ControlsSize.Small
        val error = playback.error
        // Nothing else while the viewer looks for a place, or at the menu.
        val isAll = isVisible && !timeline.isScrubbing && feedback.seek == null && menu.isEmpty()
        // A small player has only one place that is free of buttons, and there the title counts least. A phone that is
        // held upright has more of them, but there, too, the offer is where the title would end.
        val isLow = maxHeight < 360.dp
        val hasWords = playback.tracks.currentSubtitles?.isForced == false
        val isTaken =
            if (isSmall) offer != null || isLow && (hasWords || error != null) else size == ControlsSize.Tiny
        // The sign for volume and brightness is at the top.
        val hasTopRow = isAll && (isTvSize || feedback.level == null && !isMute)
        // Up to the ring around the button in the middle.
        val room: Density.() -> Float = {
            if (isTvSize) (maxHeight - size.bar).toPx()
            else (maxHeight - size.play - RingEdge).toPx() / 2 - margins.sides.top
        }

        // The sides of all parts are those of the screen. Only the title and the offer go with the language.
        CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
            Shade(isVisible, colors, size, margins, Modifier.matchParentSize())
            // With a small player the bar has the words, because the ring is close to it.
            val hasRingWords = size != ControlsSize.Tiny && !(isSmall && isVisible)
            WaitingRing(playback, colors, size, hasRingWords, Modifier.align(Alignment.Center))
            AnimatedVisibility(
                visible = isAll,
                modifier =
                    Modifier.align(Alignment.Center)
                        .padding(bottom = if (isSmall && error != null) size.bar else 0.dp)
                        .coversVideo(isAll)
                        .onPress {
                            feedback.endSeek() // or the buttons would go on fading under the finger
                            state.show()
                        },
                enter = Come,
                exit = Go,
            ) {
                if (error != null) {
                    ErrorNotice(error, player, colors, size, focus)
                } else if (!isTvSize) {
                    CenterButtons(player, playback, timeline, input, colors, size, focus)
                }
            }
            SeekSigns(feedback, colors, size)
            // What is above belongs to the middle of the picture. What follows is at its edges, where the bars are.
            Box(Modifier.matchParentSize().margins(margins)) {
                CompositionLocalProvider(LocalLayoutDirection provides direction) {
                    TopRow(
                        navigation = navigation,
                        title = title,
                        // Somebody may want to leave although there is nothing to play.
                        hasNavigation = hasTopRow || isEmpty,
                        hasTitle = hasTopRow && !isTaken,
                        size = size,
                        room = room,
                        onPress = state::show,
                        modifier =
                            if (isTvSize) Modifier.align(Alignment.BottomStart).padding(bottom = size.bar)
                            else Modifier.align(Alignment.TopStart),
                    )
                }
                LevelSigns(feedback, colors, size)
                MuteNotice(isMute && feedback.level == null && feedback.speed == null, colors, size)
                AnimatedVisibility(
                    visible = isVisible,
                    modifier =
                        Modifier.align(Alignment.BottomCenter)
                            .fillMaxWidth()
                            .coversVideo(isVisible)
                            .onPress(state::show),
                    enter = Come + slideInVertically(tween(ComeMillis)) { it / 8 },
                    exit = Go + slideOutVertically(tween(GoMillis)) { it / 8 },
                ) {
                    ControlBar(
                        player = player,
                        state = playback,
                        timeline = timeline,
                        input = input,
                        colors = colors,
                        size = size,
                        focus = focus,
                        isFullscreen = isFullscreen,
                        onFullscreenClick = onFullscreenClick,
                        onMenu = { menu = it },
                        actions = actions,
                    )
                }
                // Whoever sees an ad has to know that it is one, also without the bar.
                val ad = playback.ad
                AnimatedVisibility(
                    visible = ad != null && !isVisible && size != ControlsSize.Tiny,
                    modifier =
                        Modifier.align(Alignment.BottomStart).padding(start = size.side, bottom = size.edge + 8.dp),
                    enter = Come,
                    exit = Go,
                ) {
                    if (ad != null) Sign { AdLabel(ad, timeline, colors, size) }
                }
                AnimatedVisibility(
                    visible = timeline.isScrubbing,
                    modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = size.previewEdge),
                    enter = fadeIn(tween(ComeMillis)),
                    exit = ExitTransition.None,
                ) {
                    ScrubPreview(timeline, colors, size)
                }
                CompositionLocalProvider(LocalLayoutDirection provides direction) {
                    AnimatedContent(
                        targetState = offer,
                        // It is above the small buttons, and these are at the right in every language.
                        modifier =
                            if (isSmall) Modifier.align(Alignment.TopEnd).padding(8.dp)
                            else
                                Modifier.align(Alignment.BottomEnd)
                                    .absolutePadding(right = size.side, bottom = size.bar + 8.dp),
                        transitionSpec = { Come togetherWith Go using null },
                    ) {
                        if (it != null) OfferButton(it, player, colors, size, focus, Modifier.coversVideo(it == offer))
                    }
                }
            }
            val onMenu = { pages: List<MenuPage> -> menu = pages }
            MenuPlace(menu, onMenu, direction, player, playback, timeline, settings, colors, size, focus, margins)
            // A button shows by itself that it has the focus.
            if (isVisible && focus.isOnPicture && !isTv && inputMode.inputMode == InputMode.Keyboard) {
                Spacer(Modifier.matchParentSize().border(2.dp, colors.accent))
            }
        }
    }
}

/** It follows the room between the bars, and nothing is composed while these move. */
@Composable
private fun rememberSize(width: Dp, height: Dp, margins: Margins, isTv: Boolean): State<ControlsSize> {
    val density = LocalDensity.current
    return remember(width, height, margins, isTv, density) {
        derivedStateOf {
            val sides = margins.sides
            with(density) {
                val inner = width - (sides.left + sides.right).toDp()
                ControlsSize.of(inner, height - (sides.top + sides.bottom).toDp(), isTv)
            }
        }
    }
}

/** What comes is there at once, and what goes takes its time. */
internal const val ComeMillis = 150
internal const val GoMillis = 250
internal val Come = fadeIn(tween(ComeMillis))

/** A button works for as long as it is there, so one has to see it until then. This curve falls only at its end. */
internal val Going = FastOutLinearInEasing
internal val Go = fadeOut(tween(GoMillis, easing = Going))
