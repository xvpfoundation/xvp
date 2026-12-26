@file:JvmName("SharedPositionKt")

package com.xvpfoundation.xvp

import androidx.compose.runtime.Immutable
import java.util.Objects
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.merge

/** Where a player is at a moment. Send it to another one: in the next room, on the TV, at a friend's. */
@Immutable
public class SharedPosition(
    /** The [Media.id] of the item. */
    public val mediaId: String,
    /** Where in the item it was at [time]. */
    public val position: Duration,
    /** The time of day at which it was there. Devices whose clocks differ are that far apart. */
    public val time: Instant,
    speed: Float,
) {
    /** 0 while it stands still. */
    public val speed: Float = speed.checked("speed").coerceIn(0f, MOST)

    /** Where it is at another [time], as long as nothing else has changed. */
    internal fun at(time: Instant): Duration = position + (time - this.time) * speed.toDouble()

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is SharedPosition &&
                mediaId == other.mediaId &&
                position == other.position &&
                time == other.time &&
                speed == other.speed

    override fun hashCode(): Int = Objects.hash(mediaId, position, time, speed)

    override fun toString(): String =
        "SharedPosition(mediaId=${printed(mediaId)}, position=$position, time=$time, speed=$speed)"

    private companion object {
        /** No player is faster, and what comes from another device can be anything. */
        const val MOST = 4f
    }
}

/**
 * Where this player is, at once and after each change. Until the next one, the others can tell it from the time and the
 * speed. After [XvpPlayer.stop] and [XvpPlayer.close] it stands still where it was.
 */
public fun XvpPlayer.sharedPosition(): Flow<SharedPosition> = flow {
    var last: SharedPosition? = null
    // The first one also looks now and then whether the clock of the sound has moved away from that of the device.
    merge(progress(LOOK), state).collect {
        val now = shared(last)
        if (now != null && last?.leadsTo(now) != true) {
            last = now
            emit(now)
        }
    }
}

private fun XvpPlayer.shared(last: SharedPosition?): SharedPosition? {
    val progress = progress()
    val state = state.value
    val time = core.clock.now()
    val media = progress.media ?: return last?.run { SharedPosition(mediaId, at(time), time, 0f) }
    // Until the picture is there, it waits at the place where the seek goes.
    val speed = if (state.isPlaying && !state.isSeeking) state.speed else 0f
    return SharedPosition(media.id, progress.position, time, speed)
}

/** Whether everybody who knows this one can tell the [next]. */
private fun SharedPosition.leadsTo(next: SharedPosition): Boolean =
    mediaId == next.mediaId &&
        speed == next.speed &&
        (at(next.time) - next.position).absoluteValue <= if (speed == 0f) Duration.ZERO else NEAR

/**
 * Keeps this player where [leader] is until it is cancelled. It catches up small distances by speed and large ones by a
 * seek. It waits while the two have different items: opening the right one is up to you.
 *
 * It plays and pauses with the leader. Whoever pauses here, or pulls out the headphones, is left alone, and with
 * [XvpPlayer.play] they are back at the right place. [PlayerState.speed] is that of the leader, also while this player
 * is a little faster or slower to catch up.
 */
public suspend fun XvpPlayer.follow(leader: Flow<SharedPosition>) {
    val pursuit = Pursuit(this)
    try {
        leader.collectLatest(pursuit::keepUp)
    } finally {
        core.hurry(1f)
    }
}

private class Pursuit(private val player: XvpPlayer) {

    /**
     * Whether to play once the leader does: at the start, and when the leader has paused this player, but not if somebody
     * has done that here. Nobody wants to be loud without the headphones.
     */
    private var isToPlay = true

    /** Runs until something new comes from the leader. */
    suspend fun keepUp(leader: SharedPosition) {
        if (leader.speed == 0f) return standAt(leader)
        await { it.media?.id == leader.mediaId }
        player.setSpeed(leader.speed)
        if (isToPlay) player.play()
        isToPlay = false
        moveWith(leader)
    }

    private suspend fun standAt(leader: SharedPosition) {
        var isThere = false
        player.state.collect { state ->
            if (state.media?.id != leader.mediaId) {
                isThere = false
                return@collect
            }
            // Also if somebody presses "play" here.
            val moves = state.canPause || state.status is PlaybackStatus.Interrupted
            if (moves) {
                isToPlay = true
                player.pause()
            }
            if (moves || !isThere) {
                isThere = true
                if (player.position() != leader.position) player.seekTo(leader.position)
            }
        }
    }

    private suspend fun moveWith(leader: SharedPosition): Nothing {
        val clock = player.core.clock
        fun distance() = leader.at(clock.now()) - player.position()
        // What only begins to load can load the right place at once.
        if (!player.state.value.isReady && distance().absoluteValue > FAR) player.seekTo(leader.at(clock.now()))
        var far = FAR
        var lead = Duration.ZERO
        while (true) {
            if (!player.state.value.keepsUpWith(leader)) {
                player.core.hurry(1f)
                await { it.keepsUpWith(leader) }
            }
            val distance = distance()
            if (distance.absoluteValue > far) {
                val start = clock.now()
                player.seekTo(leader.at(start) + lead)
                await { it.isPlaying && !it.isSeeking }
                // The leader does not wait for a seek. So the next one goes ahead by what this one has taken.
                lead = (clock.now() - start).coerceIn(Duration.ZERO, LONGEST_LEAD)
                // With a bad connection each one could take longer than the one before, and nobody would see a film.
                far *= 2
            } else {
                val isNear = distance.absoluteValue <= NEAR
                if (isNear) far = FAR
                val gap = if (isNear) 0f else (distance / REST).toFloat() / leader.speed
                player.core.hurry(1 + gap.coerceIn(-HURRY, HURRY))
                delay(REST)
            }
        }
    }

    private fun PlayerState.keepsUpWith(leader: SharedPosition): Boolean =
        isPlaying && !isSeeking && media?.id == leader.mediaId

    private suspend fun await(condition: (PlayerState) -> Boolean) {
        val _ = player.state.first(condition)
    }

    private companion object {
        /** From here on, catching up by speed would take too long. */
        val FAR = 1.seconds

        /** So much faster or slower, and nobody notices it. */
        const val HURRY = 0.05f

        /** After this time it looks again. */
        val REST = 1.seconds
        val LONGEST_LEAD = 5.seconds
    }
}

/** Two players in one room can be this far apart, and nobody hears it. */
private val NEAR = 40.milliseconds
private val LOOK = 10.seconds
