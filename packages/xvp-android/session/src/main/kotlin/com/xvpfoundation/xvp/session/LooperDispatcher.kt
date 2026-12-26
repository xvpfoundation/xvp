package com.xvpfoundation.xvp.session

import android.os.Handler
import android.os.Looper
import java.lang.ref.WeakReference
import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.cancel

/**
 * Runs everything on [looper], in turn.
 *
 * @param owner what must not be collected while something waits for its turn, although nobody else may hold it. After
 *   that it can go
 */
internal class LooperDispatcher(looper: Looper, private val owner: WeakReference<*>? = null) : CoroutineDispatcher() {
    private val handler = Handler(looper)

    override fun dispatch(context: CoroutineContext, block: Runnable) {
        // A looper that has ended runs nothing any more. Whoever waits for this has to hear that.
        if (!handler.post(Turn(block, owner?.get()))) context.cancel()
    }

    private class Turn(private val block: Runnable, private var owner: Any?) : Runnable {
        override fun run() {
            block.run()
            owner = null // only now, so that it is there until the end
        }
    }
}
