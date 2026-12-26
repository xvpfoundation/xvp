package com.xvpfoundation.xvp

import java.lang.ref.PhantomReference
import java.lang.ref.ReferenceQueue
import kotlin.concurrent.thread

/**
 * Finds players that nobody can reach any more and that nobody has closed. Such a player would keep its decoders until
 * the end of the app. What still plays goes on, see [PlayerCore.abandon].
 */
internal object ForgottenPlayers {

    private val queue = ReferenceQueue<XvpPlayer>()

    /** The garbage collector tells only of references that somebody still has. */
    private val watches = HashMap<PlayerCore, Watch>()

    private var isWatching = false

    private class Watch(player: XvpPlayer, val core: PlayerCore) : PhantomReference<XvpPlayer>(player, queue)

    fun watch(player: XvpPlayer) {
        synchronized(this) {
            if (!isWatching) {
                isWatching = true
                // It sleeps until the garbage collector finds something.
                val _ = thread(isDaemon = true, name = "xvp-forgotten") { waitForThem() }
            }
            val _ = watches.getOrPut(player.core) { Watch(player, player.core) }
        }
    }

    fun release(player: XvpPlayer) {
        synchronized(this) { watches.remove(player.core)?.clear() }
    }

    private fun waitForThem() {
        while (true) {
            val watch = queue.remove() as Watch
            synchronized(this) { watches -= watch.core }
            watch.core.abandon()
        }
    }
}
