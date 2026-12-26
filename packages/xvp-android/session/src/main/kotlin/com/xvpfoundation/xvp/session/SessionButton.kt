package com.xvpfoundation.xvp.session

import android.content.Context
import androidx.annotation.DrawableRes
import androidx.compose.runtime.Immutable
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.Repeat
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/**
 * A button beside "play", "previous" and "next", on the notification, the lock screen and a watch, and in a car. Android
 * has room for few of them, so the most important one comes first.
 */
@Immutable
public class SessionButton
private constructor(
    /** Names the button for Android. No other button of the session may have the same. */
    public val id: String,
    private val look: (Context, PlayerState) -> Pair<String, Int>,
    internal val press: (XvpPlayer) -> Unit,
) {
    /**
     * A button of your own. If it changes, such as a heart that is full after a tap, give the session a new list.
     *
     * @param id names the button for Android. No other button of the session may have the same
     * @param label says what happens, for somebody who cannot see [icon]
     * @param icon white on nothing, as for a notification
     * @param onClick is called on the main thread, also while the app has no screen
     */
    public constructor(
        id: String,
        label: String,
        @DrawableRes icon: Int,
        onClick: () -> Unit,
    ) : this(id, { _, _ -> label to icon }, { onClick() })

    internal fun face(context: Context, state: PlayerState): Face {
        val (label, icon) = look(context, state)
        return Face(id, label, icon)
    }

    override fun toString(): String = "SessionButton(id=$id)"

    /** How a button looks now. */
    internal data class Face(val id: String, val label: String, @param:DrawableRes val icon: Int)

    /** Buttons that many players have, in the language of the viewer. */
    public companion object {

        /** Mixes what comes next, or brings back the order. */
        public fun shuffle(): SessionButton =
            SessionButton(
                "${PREFIX}SHUFFLE",
                { context, state ->
                    if (state.queue.isShuffled) {
                        context.getString(R.string.xvp_session_shuffle_off) to R.drawable.xvp_session_shuffle_on
                    } else {
                        context.getString(R.string.xvp_session_shuffle_on) to R.drawable.xvp_session_shuffle
                    }
                },
                { it.setShuffled(!it.state.value.queue.isShuffled) },
            )

        /** Goes from no repeat to the whole queue, to the one item, and back. */
        public fun repeat(): SessionButton =
            SessionButton(
                "${PREFIX}REPEAT",
                { context, state ->
                    when (state.queue.repeat) {
                        Repeat.Off -> context.getString(R.string.xvp_session_repeat_all) to R.drawable.xvp_session_repeat
                        Repeat.All -> context.getString(R.string.xvp_session_repeat_one) to R.drawable.xvp_session_repeat_all
                        Repeat.One -> context.getString(R.string.xvp_session_repeat_off) to R.drawable.xvp_session_repeat_one
                    }
                },
                {
                    it.setRepeat(
                        when (it.state.value.queue.repeat) {
                            Repeat.Off -> Repeat.All
                            Repeat.All -> Repeat.One
                            Repeat.One -> Repeat.Off
                        }
                    )
                },
            )

        /** Goes back [by] some seconds. */
        public fun seekBack(by: Duration = 10.seconds): SessionButton {
            require(by >= 1.seconds) { "It goes back by $by" }
            return SessionButton(
                "${PREFIX}SEEK_BACK",
                { context, _ -> context.seconds(R.plurals.xvp_session_seek_back, by) to R.drawable.xvp_session_seek_back },
                { it.seekBy(-by) },
            )
        }

        /** Goes forward [by] some seconds. */
        public fun seekForward(by: Duration = 10.seconds): SessionButton {
            require(by >= 1.seconds) { "It goes forward by $by" }
            return SessionButton(
                "${PREFIX}SEEK_FORWARD",
                { context, _ ->
                    context.seconds(R.plurals.xvp_session_seek_forward, by) to R.drawable.xvp_session_seek_forward
                },
                { it.seekBy(by) },
            )
        }

        private fun Context.seconds(text: Int, time: Duration): String {
            val seconds = time.inWholeSeconds.toInt()
            return resources.getQuantityString(text, seconds, seconds)
        }
    }
}

/** So that no button of an app has the name of one of ours. */
internal const val PREFIX = "com.xvpfoundation.xvp.session."
