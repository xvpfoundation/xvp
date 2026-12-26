package com.xvpfoundation.xvp.session

import android.app.Instrumentation
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeout

/** Runs this where players, controllers and views live, and says what came out. */
@IgnorableReturnValue
internal fun <T> Instrumentation.onMain(block: () -> T): T {
    var result: Result<T>? = null
    runOnMainSync { result = runCatching(block) }
    return checkNotNull(result).getOrThrow()
}

/** Waits until [look] finds something, or is true. It looks on the main thread. */
@IgnorableReturnValue
internal suspend fun <T : Any> Instrumentation.await(what: String, look: () -> T?): T =
    awaitHere(what) { onMain(look) }

/** The same on this thread, for what takes a while. */
@IgnorableReturnValue
internal suspend fun <T : Any> awaitHere(what: String, look: () -> T?): T =
    try {
        withTimeout(10.seconds) {
            var found = look()
            while (found == null || found == false) {
                delay(50.milliseconds)
                found = look()
            }
            found
        }
    } catch (_: TimeoutCancellationException) {
        throw AssertionError("No sign of $what")
    }
