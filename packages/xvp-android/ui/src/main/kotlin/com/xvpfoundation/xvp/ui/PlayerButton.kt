@file:JvmName("PlayerButtonKt")

package com.xvpfoundation.xvp.ui

import androidx.annotation.DrawableRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

/**
 * A button like those of [PlayerControls], for their slots and for controls of your own. It looks the same under a
 * finger, a mouse and the focus of a remote control.
 *
 * @param icon a picture of one color. It is 24 dp large in a button of 48 dp, and gets its color from [colors]
 * @param label what the button does next. It is only heard
 * @param colors the same as those of the controls
 */
@Composable
public fun PlayerButton(
    @DrawableRes icon: Int,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    colors: PlayerColors = PlayerColors(),
) {
    RoundButton(label, colors, onClick, modifier, enabled = enabled) { PlayerIcon(icon, it, 24.dp) }
}
