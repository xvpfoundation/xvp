@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import androidx.annotation.OptIn
import androidx.media3.common.Player
import androidx.media3.common.SimpleBasePlayer.MediaItemData
import androidx.media3.common.SimpleBasePlayer.State
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.PlayerMoment

/**
 * What Media3 shows, and what it takes to find out later why the position has jumped.
 *
 * @param now where it comes from
 * @param ad where the ad is, if there is one
 */
@kotlin.OptIn(InternalXvpApi::class)
internal class Moment(
    val playlist: List<MediaItemData>,
    val entry: Entry?,
    private val now: PlayerMoment,
    val content: LivePosition,
    private val ad: LivePosition,
) {
    lateinit var state: State

    /** Ends it. Positions stay where they are from now on, because Media3 tells an app where a jump began. */
    fun freeze() {
        ad.freeze()
        content.freeze()
    }

    /** Why the position is somewhere else in [next]. Null where Media3 finds it out, such as for an item that is gone. */
    fun jump(next: Moment, list: List<Entry>): Int? {
        if (entry == null || next.entry == null) return null
        val isElsewhere = next.now.jump != now.jump
        val (ad, nextAd) = now.state.ad?.index to next.now.state.ad?.index
        return when {
            entry.uid !== next.entry.uid && list.none { it.uid === entry.uid } -> null
            isElsewhere && next.now.hasFollowed -> {
                content.finish()
                Player.DISCONTINUITY_REASON_AUTO_TRANSITION
            }
            isElsewhere -> Player.DISCONTINUITY_REASON_SEEK
            ad == nextAd -> null
            isAdSkipped -> Player.DISCONTINUITY_REASON_SKIP
            else -> Player.DISCONTINUITY_REASON_AUTO_TRANSITION
        }
    }

    private val isAdSkipped: Boolean
        get() = now.state.ad?.duration?.let { ad.value < it - END_TOLERANCE } == true
}
