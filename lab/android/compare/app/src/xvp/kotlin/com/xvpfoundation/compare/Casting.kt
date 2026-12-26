package com.xvpfoundation.compare

import android.app.Activity
import android.view.ViewGroup
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.XvpVideoView
import kotlin.time.Duration.Companion.milliseconds

val casting: Casting = { activity, _ -> Xvp(activity) }

/** As an app gets it, without any setting. */
private class Xvp(private val activity: Activity) : Contestant {
    private lateinit var player: XvpPlayer

    override fun play(place: ViewGroup, addresses: List<String>) {
        player = XvpPlayer(activity)
        place.addView(XvpVideoView(activity).also { it.player = player })
        player.play(addresses.map { Media(it) })
    }

    override fun pause() = player.pause()

    override fun resume() = player.play()

    override fun seekTo(milliseconds: Long) = player.seekTo(milliseconds.milliseconds)

    override fun next() = player.next()

    override fun words(): String = "${player.state.value.status} at ${player.position()} ${player.statistics()}"
}
