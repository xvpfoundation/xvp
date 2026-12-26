package com.xvpfoundation.xvp.ui

import androidx.annotation.DrawableRes
import androidx.compose.runtime.Immutable

/** A line that an app adds to the settings of the player, such as "Report a problem". */
@Immutable
public class PlayerSetting(
    /** What the line says at its start. */
    public val title: String,
    /** What is chosen now, at the end of the line. */
    public val value: String? = null,
    /** 24 dp large. It gets the color of the others. */
    @get:DrawableRes public val icon: Int? = null,
    /** Runs when the menu closes, so there is room for a sheet of the app. */
    public val onClick: () -> Unit,
)
