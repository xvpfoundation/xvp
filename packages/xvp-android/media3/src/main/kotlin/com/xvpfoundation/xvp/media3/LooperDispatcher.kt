package com.xvpfoundation.xvp.media3

import android.os.Handler
import android.os.Looper
import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.cancel

/** Runs everything on [looper], in turn. */
internal class LooperDispatcher(looper: Looper) : CoroutineDispatcher() {
    private val handler = Handler(looper)

    override fun dispatch(context: CoroutineContext, block: Runnable) {
        // A looper that has ended runs nothing any more. Whoever waits for this has to hear that.
        if (!handler.post(block)) context.cancel()
    }
}
