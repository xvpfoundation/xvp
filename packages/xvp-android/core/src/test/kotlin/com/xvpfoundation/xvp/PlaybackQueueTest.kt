package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class PlaybackQueueTest {

    private val items = listOf(Media("one"), Media("two"), Media("three"))
    private val one = items[0]
    private val two = items[1]
    private val three = items[2]

    @Test
    fun itBeginsWithTheFirstItem() {
        val queue = PlaybackQueue(items)
        assertEquals(0, queue.index)
        assertEquals(one, queue.current)
        assertEquals(two, queue.next)
        assertNull(queue.previous)
    }

    @Test
    fun anEmptyQueueHasNoPlace() {
        for (index in listOf(-1, 0, 7)) {
            for (repeat in Repeat.entries) {
                val queue = PlaybackQueue(emptyList(), index, repeat)
                assertEquals(-1, queue.index)
                assertNull(queue.current)
                assertNull(queue.next)
                assertNull(queue.previous)
            }
        }
    }

    @Test
    fun aPlaceOutOfRangeIsTheNearestOne() {
        assertEquals(0, PlaybackQueue(items, index = -1).index)
        assertEquals(2, PlaybackQueue(items, index = 3).index)
        assertEquals(2, PlaybackQueue(items, index = Int.MAX_VALUE).index)
    }

    @Test
    fun itEndsAfterTheLastItem() {
        val queue = PlaybackQueue(items, index = 2)
        assertEquals(two, queue.previous)
        assertNull(queue.next)
    }

    @Test
    fun whoRepeatsAllGoesAround() {
        assertEquals(one, PlaybackQueue(items, index = 2, Repeat.All).next)
        assertEquals(three, PlaybackQueue(items, index = 0, Repeat.All).previous)
        assertEquals(one, PlaybackQueue(listOf(one), index = 0, Repeat.All).next)
    }

    @Test
    fun whoRepeatsOneStillHasButtonsForTheOthers() {
        val queue = PlaybackQueue(items, index = 1, Repeat.One)
        assertEquals(one, queue.previous)
        assertEquals(three, queue.next)
        assertNull(PlaybackQueue(items, index = 2, Repeat.One).next)
    }

    @Test
    fun aSongCanBeThereTwice() {
        val queue = PlaybackQueue(listOf(one, two, one), index = 2)
        assertEquals(one, queue.current)
        assertEquals(two, queue.previous)
        assertNull(queue.next)
    }

    @Test
    fun aLogNamesOnlyTheItemThatIsOpen() {
        val queue = PlaybackQueue(List(500) { Media("$it") }, index = 7)
        assertEquals(
            "PlaybackQueue(size=500, index=7, current=Media(id=7, title=null), repeat=Off, isShuffled=false)",
            queue.toString(),
        )
    }
}
