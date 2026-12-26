package com.xvpfoundation.xvp.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Loads the small picture for a finger on a timeline.
 *
 * @param load the picture for a place of the finger, from 0 to 1. Null if there is none, or none in time
 */
internal class Previews(private val load: suspend (Float) -> ImageBitmap?) {

    var picture: ImageBitmap? by mutableStateOf(null)
        private set

    /** @param finger where it is. Null if there is none */
    suspend fun follow(finger: Flow<Float?>): Unit = coroutineScope {
        var loading: Job? = null
        finger.collectLatest { place ->
            if (place == null) {
                loading?.cancel()
                picture = null
                return@collectLatest
            }
            // While the finger moves, what is on its way may come. Once it rests, only the picture of its place counts.
            withTimeoutOrNull(Patience) { loading?.join() }
            loading?.cancel()
            // A busy device sometimes has no picture in time, and a finger that rests waits for it.
            do {
                loading = launch { picture = load(place) }
                loading.join()
                delay(Pause)
            } while (picture == null)
        }
    }

    private companion object {
        val Patience = 300.milliseconds
        val Pause = 1.seconds
    }
}
