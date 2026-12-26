package com.xvpfoundation.xvp

import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Talks to a [ResumeStore] behind the back of the player, with one call after the other. A slow store holds nothing up:
 * it gets only the last place of each item, and an item that opens waits for it no longer than [PATIENCE].
 *
 * @param scope lives until the last place is saved
 */
internal class ResumeKeeper(private val store: ResumeStore, private val scope: CoroutineScope) {

    /** Whoever comes first is first, so a question waits for one other call at most. */
    private val turn = Mutex()

    /** What the store has not heard yet, or not to the end. */
    private val unsaved = LinkedHashMap<String, Stop>()

    private var isSaving = false

    /** Where the viewer stopped. Null for the beginning, also if the store fails or takes too long. */
    suspend fun load(mediaId: String): Duration? {
        synchronized(unsaved) { unsaved[mediaId]?.let { return it.position } }
        // The store may block, and then a time limit cannot stop it. So this only stops waiting for it.
        val answer = scope.async { ask { store.load(mediaId) } }
        try {
            return withTimeoutOrNull(PATIENCE) { answer.await() }
        } finally {
            answer.cancel()
        }
    }

    /** Returns at once. */
    fun save(mediaId: String, position: Duration?, duration: Duration?) {
        val isIdle =
            synchronized(unsaved) {
                unsaved[mediaId] = Stop(position, duration)
                !isSaving.also { isSaving = true }
            }
        if (isIdle) scope.launch { saveAll() }
    }

    private suspend fun saveAll() {
        while (true) {
            val (mediaId, stop) =
                synchronized(unsaved) {
                    unsaved.entries.firstOrNull()?.toPair().also { if (it == null) isSaving = false }
                } ?: return
            val _ = ask { store.save(mediaId, stop.position, stop.duration) }
            // Until here nobody had to ask the store for this place. A newer one waits behind those of other items.
            synchronized(unsaved) {
                val newer = unsaved.remove(mediaId)
                if (newer != null && newer != stop) unsaved[mediaId] = newer
            }
        }
    }

    private suspend fun <T> ask(question: suspend () -> T): T? =
        turn.withLock {
            try {
                question()
            } catch (error: Exception) {
                // Its own time limits look like a cancellation, too.
                currentCoroutineContext().ensureActive()
                logWarning("The ResumeStore failed", error)
                null
            }
        }

    private data class Stop(val position: Duration?, val duration: Duration?)

    private companion object {
        val PATIENCE = 3.seconds
    }
}

/**
 * Where a viewer wants to go on another day, by the same rules as `navigation.rs` in the engine. Nobody looks for their
 * place right after the start, in a song or in a short clip, so those begin again. Sound of ten minutes or more is a
 * podcast or a book.
 *
 * @return null in the closing credits, because whoever leaves there has seen all of it
 */
internal fun placeToKeep(position: Duration, range: ClosedRange<Duration>, isSound: Boolean): Duration? {
    val length = range.endInclusive - range.start
    val isShort = length < if (isSound) 10.minutes else 3.minutes
    val credits = if (isShort) Duration.ZERO else maxOf(length * 0.03, 15.seconds)
    return when {
        position >= range.endInclusive - credits -> null
        isShort || position - range.start < 10.seconds -> Duration.ZERO
        else -> position
    }
}
