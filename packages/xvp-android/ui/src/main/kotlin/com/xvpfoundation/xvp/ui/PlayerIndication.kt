package com.xvpfoundation.xvp.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.HoverInteraction
import androidx.compose.foundation.interaction.Interaction
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.unit.Dp
import kotlinx.coroutines.launch

/**
 * Shows under a button that it is pressed, or that a mouse is on it, and fills it when it has the focus. The button
 * then draws its icon in [PlayerColors.onAccent], so that one sees from far away where one is.
 *
 * @param corner how round it is. Without a limit it is a circle or a pill
 */
internal data class PlayerIndication(val colors: PlayerColors, val corner: Dp = Dp.Infinity) : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode =
        PlayerIndicationNode(interactionSource, colors, corner)
}

private class PlayerIndicationNode(
    private val interactions: InteractionSource,
    private val colors: PlayerColors,
    private val corner: Dp,
) : Modifier.Node(), DrawModifierNode {
    private val pressed = Animatable(0f)
    private var focused by mutableStateOf(false)

    override fun onAttach() {
        coroutineScope.launch {
            val current = mutableListOf<Interaction>()
            interactions.interactions.collect { interaction ->
                when (interaction) {
                    is PressInteraction.Press,
                    is HoverInteraction.Enter,
                    is FocusInteraction.Focus -> current += interaction
                    is PressInteraction.Release -> current -= interaction.press
                    is PressInteraction.Cancel -> current -= interaction.press
                    is HoverInteraction.Exit -> current -= interaction.enter
                    is FocusInteraction.Unfocus -> current -= interaction.focus
                }
                val light =
                    when {
                        current.any { it is PressInteraction.Press } -> PressedAlpha
                        current.any { it is HoverInteraction.Enter } -> HoveredAlpha
                        else -> 0f
                    }
                // It comes at once and goes slowly, so that one also sees a short tap.
                launch { if (light > pressed.value) pressed.snapTo(light) else pressed.animateTo(light, tween(200)) }
                focused = current.any { it is FocusInteraction.Focus }
            }
        }
    }

    override fun ContentDrawScope.draw() {
        if (focused) fill(colors.accent, alpha = 1f)
        if (pressed.value > 0f) fill(if (focused) colors.onAccent else colors.content, pressed.value)
        drawContent()
    }

    private fun ContentDrawScope.fill(color: Color, alpha: Float) {
        val radius = minOf(corner.toPx(), size.minDimension / 2)
        drawRoundRect(color, cornerRadius = CornerRadius(radius), alpha = alpha)
    }

    private companion object {
        const val PressedAlpha = 0.25f
        const val HoveredAlpha = 0.12f
    }
}
