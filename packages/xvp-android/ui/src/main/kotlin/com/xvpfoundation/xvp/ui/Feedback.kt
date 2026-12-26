package com.xvpfoundation.xvp.ui

import androidx.annotation.DrawableRes
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What the player says to a gesture or a key for a moment, because no button moves then. */
@Stable
internal class Feedback(private val scope: CoroutineScope) {

    /** How far one tap after the other went. Negative if back. */
    var seek: Duration? by mutableStateOf(null)
        private set

    /** The speed while a finger rests on the picture, or right after a key has changed it. */
    var speed: Float? by mutableStateOf(null)

    /** What the viewer changes now. */
    var level: Level? by mutableStateOf(null)
        private set

    /** From 0 to 1. It moves with the finger, so read it while drawing. */
    var levelValue: Float by mutableFloatStateOf(0f)
        private set

    enum class Level(@param:DrawableRes val icon: Int) {
        Volume(R.drawable.xvp_volume),
        Muted(R.drawable.xvp_unmute),
        Brightness(R.drawable.xvp_brightness),
    }

    private var ending: Job? = null

    /** Adds to the last one if it is still there and went the same way. */
    fun seeked(offset: Duration) {
        val before = seek?.takeIf { it.isNegative() == offset.isNegative() } ?: Duration.ZERO
        level = null
        seek = before + offset
        end(after = SeekTime)
    }

    fun changed(level: Level, value: Float) {
        seek = null
        this.level = level
        levelValue = value
        end(after = 1.seconds)
    }

    fun changedSpeed(speed: Float) {
        seek = null
        level = null
        this.speed = speed
        end(after = 1.seconds)
    }

    /** The viewer does something else now. */
    fun endSeek() {
        seek = null
    }

    private fun end(after: Duration) {
        ending?.cancel()
        ending = scope.launch {
            delay(after)
            seek = null
            level = null
            speed = null
        }
    }

    companion object {
        /** For so long another tap belongs to the ones before. */
        val SeekTime = 750.milliseconds
    }
}
