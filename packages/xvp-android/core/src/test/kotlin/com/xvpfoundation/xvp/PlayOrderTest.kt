package com.xvpfoundation.xvp

import kotlin.random.Random
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNotSame
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue

class PlayOrderTest {

    @Test
    fun anEmptyOneLeadsNowhere() {
        for (repeat in Repeat.entries) {
            val order = PlayOrder().repeating(repeat)
            assertNull(order.current)
            assertNull(order.next)
            assertNull(order.previous)
            assertNull(order.following)
        }
    }

    @Test
    fun theLastItemHasNothingBehindIt() {
        val order = orderOf("a b c", 2)
        assertNull(order.next)
        assertNull(order.following)
        assertEquals(1, order.previous)
    }

    @Test
    fun whoRepeatsAllGoesAround() {
        val order = orderOf("a b c", 2).repeating(Repeat.All)
        assertEquals(0, order.next)
        assertEquals(0, order.following)
        assertEquals(2, order.at(0).previous)
        assertEquals(0, orderOf("a").repeating(Repeat.All).following)
    }

    @Test
    fun whoRepeatsOneStaysButCanStillGo() {
        val order = orderOf("a b c", 1).repeating(Repeat.One)
        assertEquals(1, order.following)
        assertEquals(2, order.next)
        assertEquals(0, order.previous)
        assertNull(order.at(2).next)
        assertEquals(2, order.at(2).following)
    }

    @Test
    fun itSaysTheSameAsTheQueueOfTheApp() {
        for (repeat in Repeat.entries) {
            for (size in 1..3) {
                for (index in 0 until size) {
                    val order = orderOf("a b c".take(size * 2 - 1), index).repeating(repeat)
                    assertEquals(order.queue.next, order.next?.let { order[it].media })
                    assertEquals(order.queue.previous, order.previous?.let { order[it].media })
                    assertEquals(order.queue.current, order.current?.media)
                }
            }
        }
    }

    // Mixing

    @Test
    fun mixingLeavesWhatHasPlayed() {
        val order = orderOf("a b c d e f g h", 2).shuffled(true, Random(1))
        assertEquals("a b c", order.names().take(5))
        assertNotEquals("a b c d e f g h", order.names())
        assertEquals("a b c d e f g h", order.names().split(' ').sorted().joinToString(" "))
        assertTrue(order.queue.isShuffled)
        assertEquals(2, order.index)
    }

    @Test
    fun theOldOrderComesBack() {
        val mixed = orderOf("a b c d e f g h", 2).shuffled(true, Random(1)).at(5)
        val current = mixed.current
        val order = mixed.shuffled(false, Random(2))
        assertEquals("a b c d e f g h", order.names())
        assertSame(current?.key, order.current?.key)
        assertFalse(order.queue.isShuffled)
    }

    @Test
    fun mixingTwiceIsMixingOnce() {
        val order = orderOf("a b c d e f g h").shuffled(true, Random(1))
        assertSame(order, order.shuffled(true, Random(2)))
    }

    @Test
    fun anotherQueueIsMixedAsWell() {
        val order = PlayOrder().shuffled(true, Random(1)).replaced(media("a b c d e f g h"), 3, Random(1))
        assertEquals("a b c d", order.names().take(7))
        assertNotEquals("a b c d e f g h", order.names())
        assertEquals("d", order.current?.media?.id)
        assertEquals("a b c d e f g h", order.shuffled(false, Random(1)).names())
    }

    // Another queue

    @Test
    fun anEmptiedOneRemembersHowToPlay() {
        val order = orderOf("a b c", 1).repeating(Repeat.All).shuffled(true, Random(1)).emptied()
        assertEquals(PlaybackQueue(repeat = Repeat.All, isShuffled = true), order.queue)
        assertNull(order.current)
        assertNull(order.next)
        assertEquals("a", order.replaced(media("a"), 0, Random).names())
    }

    @Test
    fun theSameItemStaysInAnotherQueue() {
        val before = orderOf("a b c", 1)
        val after = before.replaced(media("x b y"), 1, Random)
        assertSame(before.current?.key, after.current?.key)
        assertNotSame(before[0].key, after[0].key)
    }

    @Test
    fun theSameItemStaysAtAnotherPlace() {
        val before = orderOf("a b c", 1)
        assertSame(before.current?.key, before.replaced(media("b x"), 0, Random).current?.key)
        // Whoever asks for the other place wants the other one.
        assertNotSame(before.current?.key, before.replaced(media("b x"), 1, Random).current?.key)
    }

    @Test
    fun theSameQueueAgainChangesNothing() {
        val order = orderOf("a b c", 1)
        assertSame(order, order.replaced(media("a b c"), 1, Random))
        assertNotSame(order, order.replaced(media("a b c"), 0, Random))
    }

    /** As after a rotation. */
    @Test
    fun theSameQueueAgainIsNotMixedAnew() {
        val order = orderOf("a b c d e f g h", 1).shuffled(true, Random(1))
        assertSame(order, order.replaced(media("a b c d e f g h"), 1, Random(2)))
    }

    /** As Media3 does after an error. It knows only the order in which the items play. */
    @Test
    fun theMixedQueueAgainKeepsTheOrderOfTheApp() {
        val order = orderOf("a b c d e f g h", 1).shuffled(true, Random(1)).at(3)
        val again = order.replaced(order.queue.items.toList(), 3, Random(2))
        assertSame(order, again)
        assertEquals("a b c d e f g h", again.shuffled(false, Random).names())
        // At another place it is another queue.
        assertNotSame(order, order.replaced(order.queue.items, 4, Random(2)))
    }

    @Test
    fun aQueueThatWasHereBeforeComesBackInBothOrders() {
        val before = orderOf("a b b c d e f", 1).shuffled(true, Random(1)).at(4)
        val after = before.emptied().replaced(before.queue.items, 4, Random(2), before.places)
        assertEquals(before.queue, after.queue)
        assertEquals(before.places, after.places)
        assertEquals("a b b c d e f", after.shuffled(false, Random).names())
        // Somebody has switched it off meanwhile, so there is only one order.
        val plain = before.emptied().shuffled(false, Random)
        val single = plain.replaced(before.queue.items, 4, Random(2), before.places)
        assertEquals(before.shuffled(false, Random).queue, single.queue)
        assertEquals(before.queue.items.indices.toList(), single.places)
    }

    @Test
    fun aPlaceOutOfRangeIsTheNearestOne() {
        assertEquals(1, orderOf("a b", 7).index)
        assertEquals(0, orderOf("a b", -7).index)
    }

    @Test
    fun twoOfTheSameHaveAPlaceEach() {
        val order = orderOf("a a", 0)
        assertNotSame(order[0].key, order[1].key)
        // The app names the place, and so it means the other one.
        assertNotSame(order.current?.key, order.at(1).current?.key)
    }

    // Changes by the app

    @Test
    fun theCurrentItemStaysWhenOthersComeAndGo() {
        val before = orderOf("a b c", 1)
        for ((items, index) in listOf("b" to 0, "x y b" to 2, "b c" to 0, "a x b c" to 2, "c b a" to 1)) {
            val edited = before.edited(media(items))
            assertFalse(edited.isCurrentGone, items)
            assertEquals(index, edited.order.index, items)
            assertSame(before.current?.key, edited.order.current?.key, items)
        }
    }

    @Test
    fun ofTwoTheNearestOneIsTheCurrentOne() {
        val before = orderOf("a b c d e", 2)
        assertEquals(1, before.edited(media("c c x x x x")).order.index)
        assertEquals(3, before.edited(media("c x x c x x")).order.index)
        // The other one is new.
        val after = before.edited(media("a c c d")).order
        assertEquals(2, after.index)
        assertSame(before.current?.key, after.current?.key)
        assertNotSame(before.current?.key, after[1].key)
    }

    @Test
    fun whatCameAfterAGoneItemIsNext() {
        val before = orderOf("a b c d", 1)
        for ((items, next) in listOf("a c d" to "c", "a d" to "d", "d c" to "c", "d x a" to "d")) {
            val edited = before.edited(media(items))
            assertTrue(edited.isCurrentGone, items)
            assertFalse(edited.isAtEnd, items)
            assertEquals(next, edited.order.current?.media?.id, items)
        }
    }

    @Test
    fun whatIsNewCanTakeThePlaceOfAGoneItem() {
        val before = orderOf("a b", 1)
        val edited = before.edited(media("a x y"))
        assertFalse(edited.isAtEnd)
        assertEquals("x", edited.order.current?.media?.id)
        assertEquals("x", before.edited(media("x y")).order.current?.media?.id)
    }

    @Test
    fun behindTheLastItemIsTheEnd() {
        val before = orderOf("a b c", 2)
        val edited = before.edited(media("a b"))
        assertTrue(edited.isAtEnd)
        assertEquals("b", edited.order.current?.media?.id)
        val round = before.repeating(Repeat.All).edited(media("a b"))
        assertFalse(round.isAtEnd)
        assertEquals("a", round.order.current?.media?.id)
    }

    @Test
    fun anotherTitleIsNoOtherItem() {
        val before = orderOf("a b", 0)
        val items = listOf(Media("a", title = "A"), Media("b", title = "B"))
        val after = before.edited(items).order
        assertEquals(items, after.queue.items)
        assertSame(before[0].key, after[0].key)
        assertSame(before[1].key, after[1].key)
    }

    @Test
    fun whatIsNewKeepsItsNeighborsInTheOldOrder() {
        val mixed = orderOf("a b c d e f", 0).shuffled(true, Random(3))
        val names = mixed.names().split(' ')
        val after = names[2]
        val changed = (names.take(3) + "x" + "y" + names.drop(3)).joinToString(" ")
        val order = mixed.edited(media(changed)).order
        assertEquals(changed, order.names())
        assertEquals("a b c d e f".replace(after, "$after x y"), order.shuffled(false, Random).names())
    }

    @Test
    fun whatIsNewInFrontStaysInFrontOfItsNeighbor() {
        val mixed = orderOf("a b c d", 2).shuffled(true, Random(1))
        val order = mixed.edited(media("x " + mixed.names())).order
        assertEquals("x a b c d", order.shuffled(false, Random).names())
    }

    @Test
    fun theSameListComesBackUntilItChanges() {
        val twice = orderOf("a b b", 1)
        // The same places in another order still say the same.
        assertSame(twice.queue.items, twice.edited(twice.queue.items.toList()).order.queue.items)
        assertSame(twice.queue.items, twice.at(2).edited(twice.queue.items.toList()).order.queue.items)
        val order = orderOf("a b c")
        assertSame(order.queue.items, order.at(2).queue.items)
        assertSame(order.queue.items, order.repeating(Repeat.All).queue.items)
    }

    /** Nothing is lost and nothing comes twice, whatever an app does. */
    @Test
    fun randomChangesKeepWhatTheyShould() {
        repeat(3000) { seed ->
            val random = Random(seed)
            var order = PlayOrder().replaced(random.media(), random.nextInt(6), random)
            repeat(8) {
                val before = order
                val keys = before.keys()
                when (random.nextInt(5)) {
                    0 -> order = order.at(random.nextInt(order.size))
                    1 -> order = order.shuffled(random.nextBoolean(), random)
                    2 -> order = order.repeating(Repeat.entries.random(random))
                    3 -> order = order.replaced(random.media(), random.nextInt(6), random)
                    else -> {
                        val items = random.media()
                        val edited = before.edited(items)
                        order = edited.order
                        assertEquals(items, order.queue.items, "seed $seed")
                        val isThere = items.any { it.id == before.current?.media?.id }
                        assertEquals(!isThere, edited.isCurrentGone, "seed $seed")
                        if (isThere) assertSame(before.current?.key, order.current?.key, "seed $seed")
                        // So many of each stay as were there, or as are wanted.
                        for (id in "abcde") {
                            val old = keys.filter { it.first == "$id" }.map { it.second }
                            val new = order.keys().filter { it.first == "$id" }.map { it.second }
                            assertEquals(minOf(old.size, new.size), new.count { it in old }, "seed $seed")
                        }
                    }
                }
                assertEquals(order.size, order.keys().map { it.second }.toSet().size, "seed $seed")
                assertTrue(order.index in 0 until order.size, "seed $seed")
                // The two orders hold the same entries.
                val given = order.shuffled(false, random)
                assertEquals(order.keys().toSet(), given.keys().toSet(), "seed $seed")
                assertSame(order.current?.key, given.current?.key, "seed $seed")
                assertEquals(given.queue.items, order.places.map { order[it].media }, "seed $seed")
            }
        }
    }

    private fun Random.media(): List<Media> = List(nextInt(1, 6)) { Media("${"abcde".random(this)}") }

    private fun PlayOrder.keys(): List<Pair<String, Entry.Key>> = List(size) { this[it].media.id to this[it].key }

    private fun PlayOrder.names(): String = queue.items.joinToString(" ") { it.id }

    private fun media(names: String): List<Media> = names.split(' ').map { Media(it) }

    private fun orderOf(names: String, index: Int = 0): PlayOrder =
        PlayOrder().replaced(media(names), index, Random(0))
}
