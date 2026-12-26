package com.xvpfoundation.xvp.media3

import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.common.Timeline
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.Repeat
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class PlaylistTest {

    private val Player.names: List<Any>
        get() = List(mediaItemCount) { currentTimeline.getWindow(it, Timeline.Window()).uid }

    private val Stage.queue: List<String>
        get() = xvp.state.value.queue.items.map { it.id }

    @Test
    fun aListThatPlaysChangesWithoutAGap() = runTest {
        val stage = Stage(this)
        stage.open("a", "b", "c")
        stage.player.moveMediaItem(0, 2)
        stage.player.addMediaItems(1, listOf(item("d"), item("e")))
        stage.player.removeMediaItem(0)
        assertEquals(listOf("d", "e", "c", "a"), stage.player.ids)
        assertEquals(listOf("d", "e", "c", "a"), stage.queue)
        assertEquals(3, stage.player.currentMediaItemIndex)
        assertEquals(List(3) { "timeline PLAYLIST_CHANGED" }, stage.news())
        stage.pass(1.seconds)
        assertTrue(stage.player.isPlaying)
        assertEquals(1_900, stage.player.currentPosition)
    }

    @Test
    fun aListThatWaitsChangesInTheSameWay() = runTest {
        val stage = Stage(this)
        stage.player.setMediaItems(listOf(item("a"), item("b"), item("c")), 1, 5_000)
        stage.player.moveMediaItem(1, 2)
        stage.player.addMediaItem(0, item("d"))
        assertEquals(listOf("d", "a", "c", "b"), stage.player.ids)
        assertEquals(3, stage.player.currentMediaItemIndex)
        assertEquals(5_000, stage.player.currentPosition)
        stage.player.prepare()
        stage.pass(1.seconds)
        assertEquals(listOf("d", "a", "c", "b"), stage.queue)
        assertEquals("b", stage.xvp.state.value.media?.id)
        assertEquals(5_000, stage.player.currentPosition)
        assertFalse(stage.player.playWhenReady)
    }

    @Test
    fun theSameItemTwiceHasTwoNames() = runTest {
        val stage = Stage(this)
        stage.open("a", "a")
        val (first, second) = stage.player.names
        assertNotEquals(first, second)
        stage.player.seekToNextMediaItem()
        assertEquals("SEEK from a 0.9 to a 0.0", stage.news().first())
        assertEquals(1, stage.player.currentMediaItemIndex)
        stage.xvp.updateQueue { it.items + Media("https://example.com/b.mp4", id = "b") }
        stage.pass(1.seconds)
        assertEquals(listOf(first, second), stage.player.names.take(2))
        assertEquals(1, stage.player.currentMediaItemIndex)
    }

    @Test
    fun anItemWithNewTitlesGoesOn() = runTest {
        val stage = Stage(this)
        stage.open("a", "b")
        val names = stage.player.names
        val titles = MediaMetadata.Builder().setTitle("New").build()
        val renamed = item("a").buildUpon().setMediaMetadata(titles).build()
        stage.player.replaceMediaItem(0, renamed)
        stage.pass(1.seconds)
        assertEquals("New", stage.player.mediaMetadata.title)
        assertEquals(renamed, stage.player.currentMediaItem)
        assertEquals(names, stage.player.names)
        assertEquals(1_900, stage.player.currentPosition)
        assertEquals("New", stage.xvp.state.value.media?.title)
    }

    @Test
    fun anotherListBeginsAnewAlsoWithTheSameItem() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.player.setMediaItem(item("a"))
        assertEquals(
            listOf("timeline PLAYLIST_CHANGED", "REMOVE from a 0.9 to a 0.0", "item a PLAYLIST_CHANGED"),
            stage.news().take(3),
        )
        stage.pass(1.seconds)
        assertTrue(stage.player.currentPosition in 700..1_000, "${stage.player.currentPosition}")
        stage.player.setMediaItem(item("b"), 30_000)
        assertEquals(30_000, stage.player.currentPosition)
        stage.pass(1.seconds)
        assertTrue(stage.player.currentPosition in 30_700..31_000, "${stage.player.currentPosition}")
        assertTrue(stage.player.isPlaying)
    }

    @Test
    fun theSameIdWithAnotherAddressIsOpenedAnew() = runTest {
        val opened = ArrayList<String>()
        val stage = Stage(this) { media -> SimulatedMedia().also { opened += media.uri } }
        stage.open("a")
        stage.player.setMediaItem(item("a").buildUpon().setUri("https://example.com/other.mp4").build())
        stage.pass(1.seconds)
        assertEquals(listOf("https://example.com/a.mp4", "https://example.com/other.mp4"), opened)
        assertTrue(stage.player.isPlaying)
        assertTrue(stage.player.currentPosition in 700..1_000, "${stage.player.currentPosition}")
    }

    @Test
    fun aListThatIsEmptiedStaysPrepared() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.player.clearMediaItems()
        assertEquals(Player.STATE_ENDED, stage.player.playbackState)
        assertTrue("item null PLAYLIST_CHANGED" in stage.news())
        stage.player.addMediaItem(item("b"))
        stage.pass(1.seconds)
        assertTrue(stage.player.isPlaying)
        assertEquals("b", stage.xvp.state.value.media?.id)
    }

    @Test
    fun aListThatMediaThreeDidNotMakeIsThereAsWell() = runTest {
        val stage = Stage(this)
        stage.xvp.play(listOf(Media("https://example.com/a.mp4", id = "a", title = "A"), Media("b")), index = 1)
        stage.pass(1.seconds)
        assertEquals(listOf("a", "b"), stage.player.ids)
        assertEquals("A", stage.player.getMediaItemAt(0).mediaMetadata.title)
        assertEquals(1, stage.player.currentMediaItemIndex)
        assertTrue(stage.player.isPlaying)
        // A list that waits is over once somebody opens another one.
        stage.player.stop()
        stage.xvp.open(Media("c"))
        stage.pass(1.seconds)
        assertEquals(listOf("c"), stage.player.ids)
        assertEquals(Player.STATE_READY, stage.player.playbackState)
    }

    @Test
    fun repeatingAndMixingReachThePlayer() = runTest {
        val stage = Stage(this)
        stage.open("a", "b", "c", "d", "e")
        assertFalse(stage.player.hasPreviousMediaItem())
        stage.player.repeatMode = Player.REPEAT_MODE_ALL
        assertEquals(Repeat.All, stage.xvp.state.value.queue.repeat)
        assertTrue(stage.player.isCommandAvailable(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM))
        assertEquals(4, stage.player.previousMediaItemIndex)
        val names = stage.player.names
        stage.player.shuffleModeEnabled = true
        assertTrue(stage.xvp.state.value.queue.isShuffled)
        // The list is in the order in which it plays.
        assertEquals(stage.queue, stage.player.ids)
        assertEquals(names.toSet(), stage.player.names.toSet())
        assertEquals("a", stage.player.currentMediaItem?.mediaId)
        assertEquals(stage.player.currentMediaItemIndex + 1, stage.player.nextMediaItemIndex)
    }

    @Test
    fun aSeekBeforePrepareAndWhileItLoadsCounts() = runTest {
        val stage = Stage(this)
        stage.player.setMediaItem(item("a"))
        stage.player.seekTo(40_000)
        assertEquals(40_000, stage.player.currentPosition)
        stage.player.prepare()
        assertEquals(40_000, stage.player.currentPosition)
        stage.player.seekTo(50_000)
        stage.pass(1.seconds)
        assertEquals(50_000, stage.player.currentPosition)
        stage.player.seekTo(7, 0)
        stage.pass(1.seconds)
        assertEquals(0, stage.player.currentMediaItemIndex)
        assertEquals(C.INDEX_UNSET, stage.player.nextMediaItemIndex)
    }

    private fun clip(id: String, address: String = id, start: Long = 0, end: Long = C.TIME_END_OF_SOURCE): MediaItem {
        val clip = MediaItem.ClippingConfiguration.Builder().setStartPositionMs(start).setEndPositionMs(end).build()
        return item(address).buildUpon().setMediaId(id).setClippingConfiguration(clip).build()
    }

    @Test
    fun aListThatIsSetBeginsAnewAlsoWithTheIdThatPlays() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.pass(5.seconds)
        for (next in listOf(clip("a"), clip("a", "other"), clip("a", "other", start = 60_000, end = 90_000))) {
            stage.player.setMediaItem(next)
            assertEquals(0, stage.player.currentPosition)
            stage.pass(2.seconds)
            assertTrue(stage.player.currentPosition in 1_500..2_000, "$next at ${stage.player.currentPosition}")
            assertEquals(next.localConfiguration?.uri.toString(), stage.xvp.state.value.media?.uri.toString())
        }
        assertEquals(30_000, stage.player.duration)
        assertTrue(stage.xvp.position() in 61.seconds..62.seconds)
    }

    @Test
    fun afterAFailureTheSameItemBeginsAnewToo() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.pass(5.seconds)
        stage.simulation.fail(XvpException.Network())
        stage.settle()
        stage.player.setMediaItem(item("a"))
        // The error stays until `prepare`, and nothing loads before.
        assertEquals(Player.STATE_IDLE, stage.player.playbackState)
        assertTrue(stage.player.playerError != null)
        stage.player.prepare()
        assertEquals(null, stage.player.playerError)
        assertEquals(0, stage.player.currentPosition)
        stage.pass(2.seconds)
        assertTrue(stage.player.currentPosition in 1_500..2_000)
    }

    @Test
    fun anItemThatIsReplacedForgetsHowLongItWas() = runTest {
        val stage = Stage(this)
        stage.open("a", "b")
        stage.player.seekToNext()
        stage.pass(1.seconds)
        fun length() = stage.player.currentTimeline.getWindow(0, Timeline.Window()).durationMs
        assertEquals(600_000, length())
        // Only another title changes nothing about that.
        stage.player.replaceMediaItem(0, clip("a").buildUpon().setMediaMetadata(MediaMetadata.EMPTY).build())
        assertEquals(600_000, length())
        stage.player.replaceMediaItem(0, clip("a", start = 10_000, end = 40_000))
        assertEquals(30_000, length())
        stage.player.replaceMediaItem(0, clip("a", "other"))
        assertEquals(C.TIME_UNSET, length())
    }

    @Test
    fun aListFromAnotherThreadCountsAlsoAfterAFailure() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.simulation.fail(XvpException.Network())
        stage.settle()
        stage.xvp.updateQueue { it.items + Media("https://example.com/b.mp4", "b") }
        stage.settle()
        stage.player.addMediaItem(item("c"))
        assertEquals(listOf("a", "b", "c"), stage.player.ids)
        stage.player.prepare()
        stage.settle()
        assertEquals(listOf("a", "b", "c"), stage.queue)
    }
}
