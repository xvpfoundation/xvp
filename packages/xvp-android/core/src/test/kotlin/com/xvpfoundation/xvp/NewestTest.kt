package com.xvpfoundation.xvp

import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlin.concurrent.thread
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest

@OptIn(ExperimentalCoroutinesApi::class)
class NewestTest {

    @Test
    fun anOlderValueComesTooLate() {
        val flow = Newest("a")
        flow.show(Version(2, "c"))
        flow.show(Version(1, "b"))
        assertEquals("c", flow.value)
        assertEquals(listOf("c"), flow.replayCache)
    }

    @Test
    fun aCollectorHearsOnlyWhatIsNew() = runTest {
        val flow = Newest("a")
        val heard = ArrayList<String>()
        backgroundScope.launch { flow.collect(heard::add) }
        runCurrent()
        flow.show(Version(1, "a"))
        runCurrent()
        flow.show(Version(2, "b"))
        flow.show(Version(3, "c")) // it was too fast for "b"
        runCurrent()
        assertEquals(listOf("a", "c"), heard)
    }

    @Test
    fun aCollectorMayShowTheNextOne() = runTest {
        val flow = Newest(0)
        val heard = ArrayList<Int>()
        backgroundScope.launch(Dispatchers.Unconfined) {
            flow.collect {
                heard += it
                if (it in 1..3) flow.show(Version(it + 1L, it + 1))
            }
        }
        flow.show(Version(1, 1))
        assertEquals(listOf(0, 1, 2, 3, 4), heard)
    }

    /** An app that finds a way to write into the state would break the player. */
    @Test
    fun nobodyCanWriteIntoIt() {
        val flow: StateFlow<Int> = Newest(0)
        assertFalse(flow is MutableStateFlow<*>)
    }

    @Test
    fun severalThreadsNeverTakeItBack() {
        val flow = Newest(0L)
        val counter = AtomicLong()
        val isOver = AtomicBoolean()
        var isInOrder = true
        val reader = thread {
            var last = 0L
            while (!isOver.get()) {
                val now = flow.value
                if (now < last) isInOrder = false
                last = now
            }
        }
        val writers =
            List(4) {
                thread {
                    repeat(50_000) {
                        val number = counter.incrementAndGet()
                        flow.show(Version(number, number))
                    }
                }
            }
        writers.forEach { it.join() }
        isOver.set(true)
        reader.join()
        assertTrue(isInOrder)
        assertEquals(200_000, flow.value)
    }
}
