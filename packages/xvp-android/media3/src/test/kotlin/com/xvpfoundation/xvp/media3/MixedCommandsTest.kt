package com.xvpfoundation.xvp.media3

import androidx.media3.common.C
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.PlaybackStatus
import com.xvpfoundation.xvp.Repeat
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.test.SimulatedMedia
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlin.random.Random
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/**
 * An app that uses both players at once, in any order. What Media3 shows is compared with a small model: a list that
 * waits is known only to Media3, and everything else is what the [XvpPlayer] says.
 */
@OptIn(InternalXvpApi::class)
@RunWith(RobolectricTestRunner::class)
class MixedCommandsTest {

    /** A list that waits for `prepare`. */
    private data class Waiting(val ids: List<String>, val index: Int = 0, val position: Duration? = null)

    private class Rehearsal(val stage: Stage, private val random: Random) {
        private val player = stage.player
        private val xvp = stage.xvp

        private var waiting: Waiting? = null
        private var wish = false
        private var hasFailed = false
        private var isPreparedEmpty = false
        private var last = 0

        /** For the message of a failure. */
        val story = ArrayList<String>()

        private val ids: List<String>
            get() = waiting?.ids ?: xvp.state.value.queue.items.map { it.id }

        private val index: Int
            get() = waiting?.index ?: xvp.state.value.queue.index

        private val hasError: Boolean
            get() = xvp.state.value.error != null

        private val isIdle: Boolean
            get() = xvp.state.value.status == PlaybackStatus.Idle

        private fun someItems(count: Int = random.nextInt(1, 4)) = List(count) { "i${last++}" }

        private fun act(name: String, block: () -> Unit) {
            story += name
            block()
        }

        /** What `stop` leaves behind, and an error as soon as the app touches the list. */
        private fun park() {
            if (isIdle) return
            val state = xvp.state.value
            hasFailed = hasError
            waiting = Waiting(ids, state.queue.index, xvp.position().takeIf { state.isReady || it.isPositive() })
        }

        private fun ofMedia3() {
            val kind = random.nextInt(14)
            // An app names a place in the list that it sees.
            if (kind >= 7) stage.settle()
            look()
            val place = if (ids.isEmpty()) 0 else random.nextInt(ids.size)
            val position = random.nextLong(100_000).milliseconds.takeIf { random.nextBoolean() }
            val time = position?.inWholeMilliseconds ?: C.TIME_UNSET
            when (kind) {
                0 -> {
                    val new = someItems()
                    val at = random.nextInt(new.size)
                    act("set $new $at $position") {
                        val isPrepared = waiting == null && !hasError && (!isIdle || isPreparedEmpty)
                        if (!isPrepared) {
                            park()
                            waiting = Waiting(new, at, position)
                        }
                        player.setMediaItems(new.map(::item), at, time)
                        if (isPrepared) assertEquals(new, xvp.state.value.queue.items.map { it.id })
                        isPreparedEmpty = false
                    }
                }
                1, 2 -> act("prepare") {
                    val before = waiting
                    val isEmpty = ids.isEmpty()
                    player.prepare()
                    if (isEmpty) isPreparedEmpty = true
                    if (before != null && !isEmpty) {
                        assertEquals(before.ids, xvp.state.value.queue.items.map { it.id })
                        assertEquals(before.index, xvp.state.value.queue.index)
                        assertEquals(before.position ?: Duration.ZERO, xvp.position())
                    }
                    waiting = null
                    hasFailed = false
                }
                3 -> act("stop") {
                    park()
                    isPreparedEmpty = false
                    player.stop()
                }
                4, 5 -> act("play") { player.play().also { wish = true } }
                6 -> act("pause") { player.pause().also { wish = false } }
                7, 8 -> if (ids.isNotEmpty()) {
                    act("seek $place $position") {
                        if (hasError) park()
                        waiting = waiting?.copy(index = place, position = position)
                        player.seekTo(place, time)
                    }
                }
                9 -> {
                    val new = someItems(1)
                    edit("add $place") { list ->
                        list.take(place) + new + list.drop(place) to { player.addMediaItem(place, item(new.single())) }
                    }
                }
                10 -> if (ids.isNotEmpty()) {
                    edit("remove $place") { list -> list - list[place] to { player.removeMediaItem(place) } }
                }
                11 -> if (ids.isNotEmpty()) {
                    val to = random.nextInt(ids.size)
                    // Media3 asks nobody if nothing moves.
                    if (to != place) {
                        edit("move $place $to") { list ->
                            val rest = list - list[place]
                            rest.take(to) + list[place] + rest.drop(to) to { player.moveMediaItem(place, to) }
                        }
                    }
                }
                12 -> if (ids.isNotEmpty()) edit("clear") { emptyList<String>() to { player.clearMediaItems() } }
                13 -> act("repeat") { player.repeatMode = random.nextInt(3) }
            }
        }

        private fun edit(name: String, change: (List<String>) -> Pair<List<String>, () -> Unit>) = act(name) {
            if (hasError) park()
            val current = ids.getOrNull(index)
            val before = waiting
            val (new, command) = change(ids)
            when {
                before != null -> {
                    val stays = new.indexOf(current)
                    waiting =
                        if (stays >= 0) before.copy(ids = new, index = stays)
                        else Waiting(new, before.index.coerceIn(0, maxOf(new.lastIndex, 0)))
                }
                isIdle && !isPreparedEmpty -> waiting = Waiting(new)
            }
            val isWaiting = waiting != null
            command()
            if (!isWaiting) {
                assertEquals(new, xvp.state.value.queue.items.map { it.id })
                isPreparedEmpty = new.isEmpty()
            }
        }

        private fun ofXvp() {
            fun media() = someItems().map { Media("https://example.com/$it.mp4", it) }
            when (random.nextInt(12)) {
                0 -> media().let {
                    act("xvp.play ${it.map(Media::id)}") { xvp.play(it, random.nextInt(it.size)) }
                    wish = true
                }
                1 -> media().let { act("xvp.open ${it.map(Media::id)}") { xvp.open(it) } }
                2, 3 -> act("xvp.play") { xvp.play().also { wish = true } }
                4 -> act("xvp.pause") { xvp.pause().also { wish = false } }
                5 -> act("xvp.stop") {
                    xvp.stop()
                    wish = false
                }
                6 -> act("xvp.seek") { xvp.seekTo(random.nextInt(600).seconds) }
                7 -> act("xvp.next") { xvp.next() }
                8 -> act("xvp.skipTo") { xvp.skipTo(random.nextInt(3)) }
                9 -> media().let { new -> act("xvp.add ${new.map(Media::id)}") { xvp.updateQueue { it.items + new } } }
                10 -> act("xvp.repeat") { xvp.setRepeat(Repeat.entries.random(random)) }
                11 -> act("xvp.speed") { xvp.setSpeed(if (random.nextBoolean()) 1f else 2f) }
            }
        }

        /** Media3 forgets what waits as soon as it sees something else. */
        private fun look() {
            if (isIdle) return
            waiting = null
            hasFailed = false
            isPreparedEmpty = false
        }

        private fun ofTheWorld() {
            when (random.nextInt(6)) {
                0 -> act("fail") { stage.simulation.fail(XvpException.Network()) }
                1 -> act("lose") {
                    // Whatever has no sound yet has nothing to lose. Only the player knows that.
                    stage.settle()
                    look()
                    stage.simulation.loseAudioFocus()
                    stage.settle()
                    wish = xvp.moment().wantsToPlay
                }
                2 -> act("interrupt") { stage.simulation.interrupt() }
                3 -> act("end of it") { stage.simulation.endInterruption() }
                else -> {
                    val time = if (random.nextInt(4) == 0) 9.seconds else random.nextInt(1, 500).milliseconds
                    act("pass $time") { stage.pass(time) }
                    look()
                }
            }
        }

        fun step() {
            when (random.nextInt(10)) {
                in 0..4 -> ofMedia3()
                in 5..7 -> ofXvp()
                else -> ofTheWorld()
            }
            // Sometimes the looper comes late.
            if (random.nextInt(3) > 0) check()
        }

        fun check() {
            stage.settle()
            look()
            val state = xvp.state.value
            assertEquals(ids, player.ids)
            if (ids.isNotEmpty()) assertEquals(index, player.currentMediaItemIndex)
            assertEquals(wish, player.playWhenReady)
            val shown =
                when {
                    waiting != null -> Player.STATE_IDLE
                    ids.isEmpty() -> if (isPreparedEmpty) Player.STATE_ENDED else Player.STATE_IDLE
                    hasError -> Player.STATE_IDLE
                    state.status == PlaybackStatus.Ended -> Player.STATE_ENDED
                    state.isSeeking || state.isWaiting || !state.isReady && !state.isPlaying -> Player.STATE_BUFFERING
                    else -> Player.STATE_READY
                }
            assertEquals(shown, player.playbackState)
            assertEquals(hasError || waiting != null && hasFailed, player.playerError != null)
            val position = if (waiting == null) xvp.position() else waiting?.position ?: Duration.ZERO
            assertEquals(position.inWholeMilliseconds, player.currentPosition)
            assertEquals(state.speed, player.playbackParameters.speed)
            assertEquals(state.queue.repeat, Repeat.entries[listOf(0, 1, 2)[player.repeatMode]])
        }
    }

    @Test
    fun mediaThreeShowsWhatThePlayerDoesWhoeverCommandsIt() {
        repeat(400) { seed ->
            runTest {
                val random = Random(seed)
                val stage = Stage(this) { SimulatedMedia(duration = random.nextInt(1, 30).seconds) }
                val rehearsal = Rehearsal(stage, random)
                try {
                    repeat(40) { rehearsal.step() }
                    rehearsal.check()
                } catch (error: Throwable) {
                    throw AssertionError("With the seed $seed after ${rehearsal.story}", error)
                }
            }
        }
    }

    @Test
    fun whatSomebodyTakesBackAtOnceIsNotLeftBehind() = runTest {
        val stage = Stage(this)
        stage.open("a")
        stage.xvp.setSpeed(2f)
        // Any command makes Media3 look at the player, before the news of it has come.
        stage.player.playlistMetadata = MediaMetadata.Builder().setTitle("List").build()
        assertEquals(2f, stage.player.playbackParameters.speed)
        stage.xvp.setSpeed(1f)
        stage.settle()
        assertEquals(1f, stage.player.playbackParameters.speed)
    }

    @Test
    fun twoThreadsAtOnceLeaveNothingWrongBehind() {
        repeat(150) { seed ->
            runTest {
                val stage = Stage(this) { SimulatedMedia(duration = 20.seconds) }
                stage.open("a", "b", "c")
                val failure = AtomicReference<Throwable>()
                val other = thread {
                    val random = Random(seed)
                    runCatching { repeat(60) { stage.xvp.command(random) } }.onFailure(failure::set)
                }
                val random = Random(-seed - 1)
                repeat(60) { stage.player.command(random).also { stage.settle() } }
                other.join()
                failure.get()?.let { throw it }
                stage.pass(200.milliseconds)

                val player = stage.player
                assertEquals(stage.xvp.moment().wantsToPlay, player.playWhenReady)
                assertEquals(stage.xvp.state.value.speed, player.playbackParameters.speed)
                // Somebody who has just come knows only what the player says.
                val fresh = stage.xvp.asMedia3Player()
                if (fresh.mediaItemCount == 0) {
                    val isOver = player.playbackState == Player.STATE_ENDED && player.mediaItemCount == 0
                    assertTrue(isOver || player.playbackState == Player.STATE_IDLE)
                } else {
                    assertEquals(fresh.ids, player.ids)
                    assertEquals(fresh.currentMediaItemIndex, player.currentMediaItemIndex)
                    assertEquals(fresh.playbackState, player.playbackState)
                    assertEquals(fresh.currentPosition, player.currentPosition)
                    assertEquals(fresh.repeatMode, player.repeatMode)
                }
                fresh.release()
            }
        }
    }

    private fun Player.command(random: Random) {
        val place = if (mediaItemCount == 0) 0 else random.nextInt(mediaItemCount)
        when (random.nextInt(12)) {
            0 -> setMediaItems(listOf(item("m${random.nextInt(9)}"), item("n${random.nextInt(9)}")))
            1, 2 -> prepare()
            3 -> stop()
            4 -> play()
            5 -> pause()
            6 -> seekTo(place, random.nextLong(20_000))
            7 -> addMediaItem(place, item("o${random.nextInt(9)}"))
            8 -> if (mediaItemCount > 0) removeMediaItem(place)
            9 -> if (mediaItemCount > 0) moveMediaItem(place, 0)
            10 -> if (mediaItemCount > 0) replaceMediaItem(place, item("p${random.nextInt(9)}"))
            11 -> shuffleModeEnabled = random.nextBoolean()
        }
    }

    private fun XvpPlayer.command(random: Random) {
        fun media(id: String) = Media("https://example.com/$id.mp4", id)
        when (random.nextInt(12)) {
            0 -> play(listOf(media("x${random.nextInt(9)}"), media("y${random.nextInt(9)}")))
            1 -> updateQueue { it.items + media("z${random.nextInt(9)}") }
            2 -> updateQueue { it.items.drop(1) }
            3 -> play()
            4 -> pause()
            5 -> stop()
            6 -> next()
            7 -> seekTo(random.nextInt(20).seconds)
            8 -> setSpeed(if (random.nextBoolean()) 1f else 2f)
            9 -> setRepeat(Repeat.entries.random(random))
            10 -> skipTo(random.nextInt(3))
            11 -> setShuffled(random.nextBoolean())
        }
    }
}
