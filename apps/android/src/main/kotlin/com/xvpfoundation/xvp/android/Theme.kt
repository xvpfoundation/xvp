package com.xvpfoundation.xvp.android

import androidx.annotation.DrawableRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.HoverInteraction
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xvpfoundation.xvp.ui.R as XvpR
import kotlinx.coroutines.launch

/** The colors of the brand. With this file the app needs no Material: Compose itself comes with the SDK. */
@Immutable
class Palette(
    val canvas: Color,
    val panel: Color,
    val body: Color,
    val quiet: Color,
    /** For links and marks on [canvas] and [panel]. */
    val accent: Color,
    /** For what fills a button, with [onFill] on it. */
    val fill: Color = Mint,
    val onFill: Color = Color(0xFF102E2A),
)

val Mint = Color(0xFF67F9D1)

private val Light =
    Palette(Color(0xFFFAF9FC), Color.White, body = Color(0xFF111114), quiet = Color(0xFF5B5C66), accent = Color(0xFF08765E))
private val Dark =
    Palette(Color(0xFF111114), Color(0xFF1D1E23), body = Color(0xFFFAF9FC), quiet = Color(0xFFABACB6), accent = Mint)

val LocalPalette = staticCompositionLocalOf { Light }

val Rounded = RoundedCornerShape(Highlight.Corner)

@Composable
fun AppTheme(isDark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val palette = if (isDark) Dark else Light
    CompositionLocalProvider(LocalPalette provides palette, LocalIndication provides Highlight(palette), content = content)
}

object Type {
    val Title = TextStyle(fontSize = 20.sp, fontWeight = FontWeight.SemiBold)
    val Label = TextStyle(fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
    val Body = TextStyle(fontSize = 15.sp, lineHeight = 21.sp)
    val Small = TextStyle(fontSize = 13.sp)
}

@Composable
fun Text(
    text: String,
    modifier: Modifier = Modifier,
    style: TextStyle = Type.Body,
    color: Color = LocalPalette.current.body,
    maxLines: Int = 1,
) = BasicText(text, modifier, style.copy(color = color), maxLines = maxLines, overflow = TextOverflow.Ellipsis)

/** @param label for a screen reader. Null if a text next to it says the same */
@Composable
fun Icon(
    @DrawableRes id: Int,
    label: String?,
    modifier: Modifier = Modifier,
    color: Color = LocalPalette.current.body,
    size: Dp = 24.dp,
) = Image(painterResource(id), label, modifier.size(size), colorFilter = ColorFilter.tint(color))

/**
 * @param isMain for the one thing that most people want to do here
 * @param isOn for a button that stays pressed. Null for all others
 */
@Composable
fun Button(
    text: String,
    onClick: () -> Unit,
    @DrawableRes icon: Int? = null,
    isMain: Boolean = false,
    isOn: Boolean? = null,
    enabled: Boolean = true,
) {
    val palette = LocalPalette.current
    val color = if (isMain) palette.onFill else if (isOn == true) palette.accent else palette.body
    val click =
        if (isOn == null) Modifier.clickable(enabled, role = Role.Button, onClick = onClick)
        else Modifier.toggleable(isOn, enabled, Role.Switch) { onClick() }
    Row(
        Modifier.alpha(if (enabled) 1f else 0.4f)
            .clip(Rounded)
            .background(if (isMain) palette.fill else palette.panel)
            .then(click)
            .heightIn(min = 48.dp)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, null, color = color)
        Text(text, style = Type.Label, color = color)
        if (isOn == true) Icon(XvpR.drawable.xvp_selected, null, color = color)
    }
}

/** @param label what it does. It is only heard */
@Composable
fun IconButton(@DrawableRes id: Int, label: String, onClick: () -> Unit) {
    Box(Modifier.clip(Rounded).clickable(role = Role.Button, onClick = onClick).size(48.dp), Alignment.Center) {
        Icon(id, label)
    }
}

/** How everything here shows that a finger, a mouse or the focus is on it. A remote control needs the ring. */
private data class Highlight(val palette: Palette) : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode = Node(interactionSource, palette)

    private class Node(private val source: InteractionSource, private val palette: Palette) :
        Modifier.Node(), DrawModifierNode {
        private var isFocused = false
        private var isTouched = false

        override fun onAttach() {
            coroutineScope.launch {
                source.interactions.collect {
                    when (it) {
                        is FocusInteraction.Focus -> isFocused = true
                        is FocusInteraction.Unfocus -> isFocused = false
                        is PressInteraction.Press,
                        is HoverInteraction.Enter -> isTouched = true
                        is PressInteraction.Release,
                        is PressInteraction.Cancel,
                        is HoverInteraction.Exit -> isTouched = false
                    }
                    invalidateDraw()
                }
            }
        }

        override fun ContentDrawScope.draw() {
            drawContent()
            val corner = CornerRadius(Corner.toPx())
            if (isTouched) drawRoundRect(palette.body, alpha = 0.1f, cornerRadius = corner)
            if (isFocused) drawRoundRect(palette.accent, style = Stroke(4.dp.toPx()), cornerRadius = corner)
        }
    }

    companion object {
        val Corner = 12.dp
    }
}
