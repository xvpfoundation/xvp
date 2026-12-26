package com.xvpfoundation.compare

import android.app.Activity
import android.view.ViewGroup

/** All that the test asks of a player. Each flavor has one, made as its documentation shows. */
interface Contestant {
    /** Makes the player and its view, and plays [addresses] one after the other. */
    fun play(place: ViewGroup, addresses: List<String>)

    fun pause()

    fun resume()

    fun seekTo(milliseconds: Long)

    fun next()

    /** What the player says of itself. It explains a result, and is never one. */
    fun words(): String
}

/** What a flavor has to give. [setup] names one of its configurations. */
typealias Casting = (activity: Activity, setup: String) -> Contestant?
