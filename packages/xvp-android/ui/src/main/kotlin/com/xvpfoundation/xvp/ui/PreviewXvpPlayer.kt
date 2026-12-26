@file:JvmName("PreviewXvpPlayerKt")

package com.xvpfoundation.xvp.ui

import com.xvpfoundation.xvp.Cue
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.Progress
import com.xvpfoundation.xvp.StillEngine
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes

/** A player for `@Preview` that shows [state] and plays nothing. */
@OptIn(InternalXvpApi::class)
public fun PreviewXvpPlayer(
    state: PlayerState = PlayerState(PlaybackStatus.Paused(), duration = 10.minutes, isReady = true),
    progress: Progress = Progress(position = 3.minutes, range = Duration.ZERO..10.minutes),
    cues: List<Cue> = emptyList(),
): XvpPlayer = XvpPlayer(StillEngine(state, progress, cues))
