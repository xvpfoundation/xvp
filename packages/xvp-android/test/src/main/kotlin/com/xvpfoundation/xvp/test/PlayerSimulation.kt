package com.xvpfoundation.xvp.test

import com.xvpfoundation.xvp.Ad
import com.xvpfoundation.xvp.Cue
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.PauseReason
import com.xvpfoundation.xvp.PlayerEvent
import com.xvpfoundation.xvp.SimulatedEngine
import com.xvpfoundation.xvp.SimulatedItem
import com.xvpfoundation.xvp.SubtitleFile
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.job
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope

/**
 * A real [XvpPlayer] on an engine that plays nothing, for tests on the JVM. Its clock is that of [scope]: a film of two
 * hours passes in no time with `advanceTimeBy(2.hours)`. Queue, state and commands are the code of the real one. It
 * always has ten seconds loaded ahead, which still play after [stall] and [disconnect].
 *
 * @param onEvent as in [XvpPlayer]
 * @param catalog what each item is. It is asked when the item opens
 */
@OptIn(ExperimentalCoroutinesApi::class, InternalXvpApi::class)
public class PlayerSimulation(
    scope: TestScope,
    onEvent: (PlayerEvent) -> Unit = {},
    catalog: (Media) -> SimulatedMedia = { SimulatedMedia() },
) {
    private val engine =
        SimulatedEngine(
            scope.backgroundScope,
            StandardTestDispatcher(scope.testScheduler),
            scope.testScheduler.timeSource,
            scope.testScheduler.currentTime.milliseconds,
        ) { media ->
            catalog(media).run { SimulatedItem(duration, loadsIn, tracks, metadata, chapters, videoSize, error) }
        }

    /** The player to give to your code. The end of the scope closes it. */
    public val player: XvpPlayer = engine.newPlayer(onEvent)

    init {
        val _ = scope.backgroundScope.coroutineContext.job.invokeOnCompletion { player.close() }
    }

    /** No more media arrives until [recover]. */
    public fun stall(): Unit = engine.stall()

    /** The network is gone until [recover]. */
    public fun disconnect(): Unit = engine.disconnect()

    /** Ends [stall] and [disconnect]. An item that has failed in the meantime needs [XvpPlayer.play]. */
    public fun recover(): Unit = engine.recover()

    /** The current item fails now. */
    public fun fail(error: XvpException): Unit = engine.fail(error)

    /** Nobody can read one of the [Media.subtitles] of the current item. */
    public fun failSubtitles(file: SubtitleFile, error: XvpException): Unit = engine.failSubtitles(file, error)

    /** Another app takes the sound for a moment, or the app goes to the background, until [endInterruption]. */
    public fun interrupt(reason: PauseReason = PauseReason.OtherApp): Unit = engine.interrupt(reason)

    /** Ends [interrupt]. The item goes on if somebody still wants it to play. */
    public fun endInterruption(): Unit = engine.endInterruption()

    /** Another app takes the sound for good, such as another player. */
    public fun loseAudioFocus(): Unit = engine.loseFocus(PauseReason.OtherApp)

    /** The headphones go away, which pauses the player with [PauseReason.Disconnected]. */
    public fun unplugHeadphones(): Unit = engine.unplugHeadphones()

    /** Shows an ad over the item, or none. */
    public fun showAd(ad: Ad?): Unit = engine.showAd(ad)

    /** Shows [cues] at once, whatever times they have. An empty list takes them away. */
    public fun showCues(cues: List<Cue>): Unit = engine.showCues(cues)
}
