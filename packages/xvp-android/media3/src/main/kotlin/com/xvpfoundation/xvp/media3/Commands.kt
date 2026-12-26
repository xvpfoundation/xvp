@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import androidx.annotation.OptIn
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.Repeat

/** What works now. Media3 ignores everything else, and a controller shows no button for it. */
internal fun commands(
    hasItem: Boolean,
    isAd: Boolean,
    isLive: Boolean,
    index: Int,
    last: Int,
    repeat: Repeat,
): Player.Commands {
    val canSeek = hasItem && !isAd
    val isRound = repeat == Repeat.All
    return Player.Commands.Builder()
        .addAll(*ALWAYS)
        .addIf(Player.COMMAND_SEEK_TO_DEFAULT_POSITION, canSeek)
        .addIf(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM, canSeek)
        .addIf(Player.COMMAND_SEEK_TO_MEDIA_ITEM, canSeek)
        .addIf(Player.COMMAND_SEEK_BACK, canSeek)
        .addIf(Player.COMMAND_SEEK_FORWARD, canSeek)
        .addIf(Player.COMMAND_SEEK_TO_PREVIOUS, canSeek)
        .addIf(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM, canSeek && (index > 0 || isRound))
        // Behind the last item, this goes to the live edge.
        .addIf(Player.COMMAND_SEEK_TO_NEXT, canSeek && (index < last || isRound || isLive))
        .addIf(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM, canSeek && (index < last || isRound))
        .build()
}

/**
 * What works at any time. The attributes of the sound and the volume of the device are not here: the player has the
 * first from its constructor, and leaves the second to the device.
 */
private val ALWAYS =
    intArrayOf(
        Player.COMMAND_PLAY_PAUSE,
        Player.COMMAND_PREPARE,
        Player.COMMAND_STOP,
        Player.COMMAND_SET_SPEED_AND_PITCH,
        Player.COMMAND_SET_SHUFFLE_MODE,
        Player.COMMAND_SET_REPEAT_MODE,
        Player.COMMAND_GET_CURRENT_MEDIA_ITEM,
        Player.COMMAND_GET_TIMELINE,
        Player.COMMAND_GET_METADATA,
        Player.COMMAND_SET_PLAYLIST_METADATA,
        Player.COMMAND_SET_MEDIA_ITEM,
        Player.COMMAND_CHANGE_MEDIA_ITEMS,
        Player.COMMAND_GET_TRACKS,
        Player.COMMAND_SET_TRACK_SELECTION_PARAMETERS,
        Player.COMMAND_GET_VOLUME,
        Player.COMMAND_SET_VOLUME,
        Player.COMMAND_SET_VIDEO_SURFACE,
        Player.COMMAND_GET_TEXT,
        Player.COMMAND_RELEASE,
    )
