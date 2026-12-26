package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel

/** The garbage collector has a part in these, so they run on real threads and in real time. */
@OptIn(InternalXvpApi::class)
class ForgottenPlayersTest {

    private val life = CoroutineScope(Job())
    private val engine = SimulatedEngine(life, Dispatchers.Default, TimeSource.Monotonic) { SimulatedItem(loadsIn = 1.milliseconds) }
    private val wire = Wire(engine)
    private val core = PlayerCore(wire)

    private val isClosed: Boolean
        get() = synchronized(wire.said) { Wire.Close in wire.said }

    @Test
    fun whoeverIsForgottenIsClosed() {
        withLogger({ _, _, _ -> }) {
            openAndForget()
            assertTrue(waitUntil { isClosed })
        }
        life.cancel()
    }

    /** What somebody hears must not stop only because a screen has gone. */
    @Test
    fun whatPlaysGoesOnUntilItStops() {
        val lines = ArrayList<String>()
        withLogger({ _, message, _ -> synchronized(lines) { lines += message } }) {
            openAndForget(plays = true)
            assertFalse(waitUntil(0.5.seconds) { isClosed })
            assertTrue(core.state.value.isPlaying)
            engine.interrupt(PauseReason.OtherApp)
            assertFalse(waitUntil(0.1.seconds) { isClosed })
            // Somebody pulls the headphones out, and then nobody can start it again.
            engine.unplugHeadphones()
            assertTrue(waitUntil { isClosed })
        }
        assertTrue(lines.single().startsWith("Nobody has closed a player."))
        life.cancel()
    }

    @Test
    fun whoeverHoldsAPlayerKeepsIt() {
        val player = XvpPlayer(core)
        player.open(Media("a"))
        assertFalse(waitUntil(0.3.seconds) { isClosed })
        player.close()
        assertTrue(isClosed)
        life.cancel()
    }

    /** In a function of its own, so that no register remembers the player. */
    private fun openAndForget(plays: Boolean = false) {
        val player = XvpPlayer(core)
        if (plays) player.play(Media("a")) else player.open(Media("a"))
        if (plays) assertTrue(waitUntil { player.state.value.isPlaying })
    }

    private fun waitUntil(limit: kotlin.time.Duration = 10.seconds, condition: () -> Boolean): Boolean {
        val start = TimeSource.Monotonic.markNow()
        while (!condition()) {
            if (start.elapsedNow() > limit) return false
            System.gc()
            Thread.sleep(10)
        }
        return true
    }
}
