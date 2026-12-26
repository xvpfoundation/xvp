package com.xvpfoundation.xvp.media3

import androidx.media3.common.C
import androidx.media3.common.Player
import androidx.media3.common.Timeline
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.XvpException
import kotlin.random.Random
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** A list with shuffle on has two orders, and both stay while nothing is open. */
@OptIn(InternalXvpApi::class)
@RunWith(RobolectricTestRunner::class)
class MixedListTest {

    /** So many that nobody mixes them twice in the same way. */
    private val letters = ('a'..'p').map { "$it" }

    private val Player.names: List<Any>
        get() = List(mediaItemCount) { currentTimeline.getWindow(it, Timeline.Window()).uid }

    private val Stage.queue: List<String>
        get() = xvp.state.value.queue.items.map { it.id }

    /** Plays the third one of a mixed list. */
    private fun Stage.openMixed() {
        open(*letters.toTypedArray())
        player.shuffleModeEnabled = true
        assertNotEquals(letters, player.ids)
        player.seekTo(2, 5_000)
        pass(1.seconds)
    }

    private fun Stage.fail() {
        simulation.fail(XvpException.Network())
        settle()
        assertTrue(player.playerError != null)
    }

    /** Media3 and the player show [mixed], and then the order of the app. */
    private fun Stage.assertBothOrders(mixed: List<String>, given: List<String> = letters) {
        settle()
        val current = player.currentMediaItem?.mediaId
        assertEquals(mixed, player.ids)
        assertEquals(mixed, queue)
        player.shuffleModeEnabled = false
        settle()
        assertEquals(given, player.ids)
        assertEquals(given, queue)
        assertEquals(current, player.currentMediaItem?.mediaId)
    }

    @Test
    fun prepareAfterAFailureKeepsBothOrders() = runTest {
        val stage = Stage(this)
        stage.openMixed()
        val mixed = stage.player.ids
        val names = stage.player.names
        stage.fail()
        stage.player.prepare()
        stage.pass(1.seconds)
        assertTrue(stage.player.isPlaying)
        assertEquals(2, stage.player.currentMediaItemIndex)
        assertEquals(names, stage.player.names)
        stage.assertBothOrders(mixed)
    }

    @Test
    fun prepareAfterStopKeepsBothOrders() = runTest {
        val stage = Stage(this)
        stage.openMixed()
        val mixed = stage.player.ids
        val names = stage.player.names
        val position = stage.player.currentPosition
        stage.player.stop()
        assertEquals(mixed, stage.player.ids)
        stage.player.prepare()
        assertEquals(position, stage.player.currentPosition)
        assertEquals(2, stage.player.currentMediaItemIndex)
        assertEquals(names, stage.player.names)
        stage.assertBothOrders(mixed)
    }

    @Test
    fun aSeekAfterAFailureKeepsBothOrders() = runTest {
        val stage = Stage(this)
        stage.openMixed()
        val mixed = stage.player.ids
        stage.fail()
        stage.player.seekTo(5, 7_000)
        stage.player.prepare()
        assertEquals(5, stage.player.currentMediaItemIndex)
        assertEquals(7_000, stage.player.currentPosition)
        stage.assertBothOrders(mixed)
    }

    @Test
    fun theOrderOfTheAppComesBackAlsoWhileNothingIsOpen() = runTest {
        val stage = Stage(this)
        stage.openMixed()
        val current = stage.player.currentMediaItem
        val position = stage.player.currentPosition
        stage.player.stop()
        stage.player.shuffleModeEnabled = false
        assertEquals(letters, stage.player.ids)
        assertEquals(current, stage.player.currentMediaItem)
        assertEquals(position, stage.player.currentPosition)
        stage.player.prepare()
        assertEquals(letters, stage.queue)
        assertEquals(current?.mediaId, stage.xvp.state.value.media?.id)
        assertEquals(position, stage.player.currentPosition)
    }

    @Test
    fun aStoppedListIsMixedAtOnceAndOnlyOnce() = runTest {
        val stage = Stage(this)
        stage.open(*letters.toTypedArray())
        stage.player.seekTo(2, 0)
        stage.player.stop()
        stage.player.shuffleModeEnabled = true
        val mixed = stage.player.ids
        assertNotEquals(letters, mixed)
        assertEquals(letters.take(3), mixed.take(3))
        assertEquals(2, stage.player.currentMediaItemIndex)
        stage.player.prepare()
        stage.assertBothOrders(mixed)
    }

    @Test
    fun theAppCanSwitchItWithThePlayerItself() = runTest {
        val stage = Stage(this)
        stage.openMixed()
        stage.player.stop()
        stage.xvp.setShuffled(false)
        stage.settle()
        assertFalse(stage.player.shuffleModeEnabled)
        assertEquals(letters, stage.player.ids)
    }

    @Test
    fun whatChangesWhileItIsStoppedChangesInBothOrders() = runTest {
        for (fails in listOf(false, true)) {
            val stage = Stage(this)
            stage.openMixed()
            val mixed = stage.player.ids
            if (fails) stage.fail() else stage.player.stop()
            stage.player.addMediaItems(4, listOf(item("x"), item("y")))
            stage.player.addMediaItem(0, item("z"))
            stage.player.removeMediaItem(stage.player.ids.indexOf(mixed[7]))
            stage.player.moveMediaItem(stage.player.ids.indexOf(mixed[9]), stage.player.mediaItemCount - 1)
            val changed = listOf("z") + mixed.take(4) + "x" + "y" + (mixed.drop(4) - mixed[7] - mixed[9]) + mixed[9]
            // What is new stays with its neighbor, and what was only moved goes back.
            val given =
                letters.flatMap {
                    when (it) {
                        mixed[0] -> listOf("z", it)
                        mixed[3] -> listOf(it, "x", "y")
                        mixed[7] -> emptyList()
                        else -> listOf(it)
                    }
                }
            assertEquals(changed, stage.player.ids)
            stage.player.prepare()
            assertEquals(mixed[2], stage.player.currentMediaItem?.mediaId)
            stage.assertBothOrders(changed, given)
        }
    }

    @Test
    fun aListThatWasNeverOpenIsMixedWhenItOpens() = runTest {
        val stage = Stage(this)
        stage.player.shuffleModeEnabled = true
        stage.player.setMediaItems(letters.map(::item), 2, 0)
        assertEquals(letters, stage.player.ids)
        stage.player.prepare()
        assertNotEquals(letters, stage.queue)
        assertEquals(letters.take(3), stage.queue.take(3))
        stage.assertBothOrders(stage.queue)
        // The same for one that takes the place of a list that was open.
        stage.player.shuffleModeEnabled = true
        stage.player.stop()
        val others = letters.map { it + it }
        stage.player.setMediaItems(others.map(::item))
        assertEquals(others, stage.player.ids)
        stage.player.prepare()
        assertNotEquals(others, stage.queue)
        stage.assertBothOrders(stage.queue, others)
    }

    @Test
    fun aListThatIsEmptiedAndFilledWhileItIsStoppedIsANewOne() = runTest {
        val stage = Stage(this)
        stage.open("x", "y", "z")
        stage.player.shuffleModeEnabled = true
        stage.player.stop()
        stage.player.clearMediaItems()
        stage.player.addMediaItems(letters.map(::item))
        assertEquals(letters, stage.player.ids)
        stage.player.prepare()
        assertNotEquals(letters, stage.queue)
        stage.assertBothOrders(stage.queue)
    }

    /** The app names the place in its own order, and the player has another one. */
    @Test
    fun theSameListAgainBeginsAtTheItemThatTheAppNames() = runTest {
        val stage = Stage(this)
        stage.openMixed()
        // Behind the current one, which has another place in the two orders now.
        stage.player.seekToNextMediaItem()
        stage.pass(1.seconds)
        val mixed = stage.player.ids
        val current = checkNotNull(stage.player.currentMediaItem).mediaId
        stage.player.setMediaItems(letters.map(::item), letters.indexOf(current), C.TIME_UNSET)
        assertEquals(current, stage.player.currentMediaItem?.mediaId)
        assertEquals(0, stage.player.currentPosition)
        stage.assertBothOrders(mixed)
    }

    /** The core has the rule for a list that is open, and [Parked] the same for one that is not. */
    @Test
    fun aStoppedListChangesInTheSameWayAsOneThatPlays() {
        repeat(300) { seed ->
            val random = Random(seed)
            val items = List(random.nextInt(1, 8)) { Entry(item("$it")) }
            var parked = Parked(items, random.nextInt(items.size), wasOpen = true).shuffled(true)
            runTest {
                val stage = Stage(this)
                fun Parked.media(): List<Media> = entries.map { it.media }
                stage.xvp.setShuffled(true)
                stage.xvp.open(parked.media(), parked.index, checkNotNull(parked.places))
                repeat(6) { round ->
                    val new = List(random.nextInt(3)) { Entry(item("$round $it")) }
                    val stays = parked.entries[parked.index]
                    parked =
                        parked.edited { old ->
                            val rest = (old - stays).filter { random.nextInt(4) > 0 } + new
                            val at = random.nextInt(rest.size + 1)
                            rest.shuffled(random).let { it.take(at) + stays + it.drop(at) }
                        }
                    stage.xvp.updateQueue { parked.media() }
                    assertEquals(stage.xvp.state.value.queue.index, parked.index, "seed $seed")
                }
                stage.xvp.setShuffled(false)
                val plain = parked.shuffled(false)
                assertEquals(stage.xvp.state.value.queue.items, plain.media(), "seed $seed")
                assertEquals(stage.xvp.state.value.queue.index, plain.index, "seed $seed")
            }
        }
    }
}
