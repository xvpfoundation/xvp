package com.xvpfoundation.xvp.android

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.ui.ControlsState
import com.xvpfoundation.xvp.ui.PictureInPictureState
import com.xvpfoundation.xvp.ui.PlayerButton
import com.xvpfoundation.xvp.ui.PlayerColors
import com.xvpfoundation.xvp.ui.PlayerControls
import com.xvpfoundation.xvp.ui.PlayerTitle
import com.xvpfoundation.xvp.ui.R as XvpR

/** The controls of the SDK, with what this app puts into their slots. */
@Composable
fun Controls(
    player: XvpPlayer,
    state: ControlsState,
    fullscreen: FullscreenState,
    pip: PictureInPictureState,
    onClose: () -> Unit,
) {
    val isTv = isTv()
    PlayerControls(
        player,
        state,
        colors = Colors,
        onFullscreenClick = fullscreen.onClick,
        navigation = {
            // A remote control has a button for that.
            if (!isTv) {
                val label = stringResource(XvpR.string.xvp_back)
                PlayerButton(XvpR.drawable.xvp_back, label, { if (!fullscreen.leave()) onClose() })
            }
        },
        title = { if (fullscreen.isOn) PlayerTitle(player) }, // elsewhere the details have it
        actions = {
            if (pip.isAvailable && !isTv) {
                PlayerButton(R.drawable.small_window, stringResource(R.string.small_window), pip::enter)
            }
            if (fullscreen.isOn) {
                PlayerButton(R.drawable.details, stringResource(R.string.details), fullscreen::toggleDetails)
            }
        },
    )
}

private val Colors = PlayerColors(accent = Mint)
