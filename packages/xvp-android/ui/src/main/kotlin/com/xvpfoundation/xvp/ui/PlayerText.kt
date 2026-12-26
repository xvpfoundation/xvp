package com.xvpfoundation.xvp.ui

import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.TextUnit

/**
 * All words of the controls. Each runs in its own direction, also in an app of the other direction.
 *
 * @param align null for the side where the lines of the app begin
 */
@Composable
internal fun PlayerText(
    text: String,
    color: Color,
    size: TextUnit,
    modifier: Modifier = Modifier,
    weight: FontWeight = FontWeight.Medium,
    align: TextAlign? = null,
    maxLines: Int = 1,
    hasShadow: Boolean = false,
    autoSize: TextAutoSize? = null,
) {
    val start = if (LocalLayoutDirection.current == LayoutDirection.Ltr) TextAlign.Left else TextAlign.Right
    BasicText(
        text = text,
        modifier = modifier,
        style =
            TextStyle(
                color = color,
                fontSize = size,
                fontWeight = weight,
                fontFeatureSettings = "tnum", // or times would tremble
                textAlign = align ?: start,
                textDirection = TextDirection.Content,
                shadow = if (hasShadow) SoftShadow else null,
            ),
        overflow = TextOverflow.Ellipsis,
        maxLines = maxLines,
        autoSize = autoSize,
    )
}

/** For words that lie on the picture itself. */
private val SoftShadow = Shadow(Color.Black.copy(alpha = 0.75f), Offset(0f, 1f), blurRadius = 6f)

/** For words with little room around them. They grow with the setting of the viewer, but not without end. */
@Composable
internal fun LimitedFontScale(content: @Composable () -> Unit) {
    val density = LocalDensity.current
    val limited = Density(density.density, density.fontScale.coerceAtMost(1.5f))
    CompositionLocalProvider(LocalDensity provides limited, content)
}
