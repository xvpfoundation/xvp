package com.xvpfoundation.xvp.ui

import androidx.compose.ui.graphics.Color
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.time.Duration.Companion.seconds
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Compose skips a composable only if equal values are equal, and shows a change only if others are not. */
@RunWith(RobolectricTestRunner::class)
class ValuesTest {

    private fun assertDiffer(same: () -> Any, vararg others: Any) {
        assertEquals(same(), same())
        assertEquals(same().hashCode(), same().hashCode())
        val all = others.toList() + same()
        assertEquals(all.size, all.toSet().size, "$all")
        assertEquals(all.size, all.map { it.toString() }.toSet().size, "$all")
        assertEquals(all.size, all.map { it.hashCode() }.toSet().size, "$all")
        assertNotEquals(same(), Any())
    }

    @Test
    fun colors() =
        assertDiffer(
            { PlayerColors() },
            PlayerColors(content = Color.Yellow),
            PlayerColors(accent = Color.Yellow),
            PlayerColors(live = Color.Yellow),
            PlayerColors(scrim = Color.Yellow),
        )

    @Test
    fun input() =
        assertDiffer(
            { PlayerInput() },
            PlayerInput(seekStep = 15.seconds),
            PlayerInput(holdSpeed = 3f),
            PlayerInput(swipes = true),
            PlayerInput(keys = false),
        )

    @Test
    fun textOnTheAccentCanBeRead() {
        for (light in listOf(Color.White, Color.Yellow, Color.Cyan, Color(0xFFFFB000))) {
            assertEquals(Color.Black, PlayerColors(accent = light).onAccent)
        }
        for (dark in listOf(Color.Black, Color.Blue, Color.Red, Color(0xFF6750A4))) {
            assertEquals(Color.White, PlayerColors(accent = dark).onAccent)
        }
    }
}
