package com.xvpfoundation.xvp

import kotlin.coroutines.CoroutineContext
import kotlin.random.Random
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Delay
import kotlinx.coroutines.InternalCoroutinesApi
import kotlinx.coroutines.Runnable
import kotlinx.coroutines.test.TestDispatcher

/**
 * Coroutines and news that wait for their turn, on the clock of a test. The test runs them one at a time, in random order
 * and whenever it likes, as several threads might. With the same [random] all of it happens in the same order again.
 */
@OptIn(InternalCoroutinesApi::class)
internal class Turns(private val random: Random, clock: TestDispatcher) : CoroutineDispatcher(), Delay by clock {

    private val tasks = ArrayList<Runnable>()

    /** What the engine says about media, and what the device says. Each of the two keeps its order. */
    private val news = ArrayDeque<() -> Unit>()
    private val notices = ArrayDeque<() -> Unit>()
    private val lines = listOf(news, notices)

    override fun dispatch(context: CoroutineContext, block: Runnable) {
        tasks += block
    }

    fun queueNews(tell: () -> Unit) {
        news += tell
    }

    fun queueNotice(tell: () -> Unit) {
        notices += tell
    }

    /** Runs one of all that wait. Returns false if nothing does. */
    @IgnorableReturnValue
    fun runOne(): Boolean {
        val waiting = lines.filter { it.isNotEmpty() }
        val count = tasks.size + waiting.size
        if (count == 0) return false
        val place = random.nextInt(count)
        if (place < tasks.size) tasks.removeAt(place).run() else waiting[place - tasks.size].removeFirst().invoke()
        return true
    }

    /** Runs all of them, and what follows from them. */
    fun runAll() {
        var count = 0
        while (runOne()) check(++count < 10_000) { "It never comes to rest" }
    }
}

/**
 * Everything that the engine says takes a while to get to the player.
 *
 * @param onTold hears the news as well, a moment before the player
 */
@OptIn(InternalXvpApi::class)
internal class LateWire(engine: PlayerEngine, private val turns: Turns, private val onTold: PlayerEngine.Listener) :
    Wire(engine) {

    override fun start(listener: Listener): Unit =
        super.start(
            object : Listener {
                override fun onNews(news: News) = turns.queueNews { tell(listener) { onNews(news) } }

                override fun onFailed(item: Int, number: Int, error: XvpException) =
                    turns.queueNews { tell(listener) { onFailed(item, number, error) } }

                override fun onRecovered(item: Int, error: XvpException) =
                    turns.queueNews { tell(listener) { onRecovered(item, error) } }

                override fun onUseless(news: News.Useless, error: XvpException) =
                    turns.queueNews { tell(listener) { onUseless(news, error) } }

                override fun onHeld(reason: PauseReason?) = turns.queueNotice { tell(listener) { onHeld(reason) } }

                override fun onStopped(wish: Int, reason: PauseReason) =
                    turns.queueNotice { tell(listener) { onStopped(wish, reason) } }

                override fun onAudioDeviceLost() = turns.queueNotice { tell(listener) { onAudioDeviceLost() } }
            }
        )

    private inline fun tell(listener: Listener, word: Listener.() -> Unit) {
        onTold.word()
        listener.word()
    }
}
