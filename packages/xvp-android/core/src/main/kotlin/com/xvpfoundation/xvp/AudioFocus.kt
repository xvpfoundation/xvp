package com.xvpfoundation.xvp

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioManager
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow

/** What the sound is, for Android. */
internal val AudioOptions.attributes: AudioAttributes
    get() =
        AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(
                when (content) {
                    AudioContent.Movie -> AudioAttributes.CONTENT_TYPE_MOVIE
                    AudioContent.Music -> AudioAttributes.CONTENT_TYPE_MUSIC
                    AudioContent.Speech -> AudioAttributes.CONTENT_TYPE_SPEECH
                }
            )
            .build()

/**
 * Asks Android for the sound. All calls come one after the other, and can take a moment.
 *
 * @param hear learns what is true of the question with this number, on any thread. [Focus.None] is a loss for good
 */
internal class AudioFocus(context: Context, private val audio: AudioOptions, private val hear: (Int, Focus) -> Unit) {

    private val manager = context.getSystemService(AudioManager::class.java)
    private var request: AudioFocusRequest? = null

    /** Asks, and says whether that has worked. [Focus.None] is a refusal. */
    fun ask(number: Int): Focus {
        giveBack()
        val isSpeech = audio.content == AudioContent.Speech
        val request =
            AudioFocusRequest.Builder(
                    when (audio.otherAudio) {
                        OtherAudio.Pauses -> AudioManager.AUDIOFOCUS_GAIN_TRANSIENT
                        OtherAudio.GetsQuieter -> AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK
                        else -> AudioManager.AUDIOFOCUS_GAIN
                    }
                )
                .setAudioAttributes(audio.attributes)
                // During a call Android then says yes later, and not no.
                .setAcceptsDelayedFocusGain(true)
                // Android makes music quieter by itself. Nobody can follow two voices.
                .setWillPauseWhenDucked(isSpeech)
                .setOnAudioFocusChangeListener({ change -> focusAfter(change, isSpeech)?.let { hear(number, it) } }, deviceHandler)
                .build()
        this.request = request
        val answer =
            try {
                manager.requestAudioFocus(request)
            } catch (_: SecurityException) {
                AudioManager.AUDIOFOCUS_REQUEST_FAILED // older versions say it this way if somebody has forbidden it
            }
        return when (answer) {
            AudioManager.AUDIOFOCUS_REQUEST_GRANTED -> Focus.Granted
            AudioManager.AUDIOFOCUS_REQUEST_DELAYED -> Focus.Held
            else -> Focus.None
        }
    }

    fun giveBack() {
        request?.let { val _ = manager.abandonAudioFocusRequest(it) }
        request = null
    }
}

/** What a word of Android means. Null if nothing changes for us. */
private fun focusAfter(change: Int, isSpeech: Boolean): Focus? =
    when (change) {
        AudioManager.AUDIOFOCUS_GAIN -> Focus.Granted
        AudioManager.AUDIOFOCUS_LOSS -> Focus.None
        AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> Focus.Held
        AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> Focus.Held.takeIf { isSpeech }
        else -> null
    }

/** Says when headphones or a speaker go away, before the sound goes elsewhere. */
internal fun Context.unplugs(): Flow<Unit> = callbackFlow {
    val receiver =
        object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                val _ = trySend(Unit)
            }
        }
    val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
    val _ = registerReceiver(receiver, filter, null, deviceHandler)
    awaitClose { unregisterReceiver(receiver) }
}

/** Says when [device] is gone. */
internal fun Context.removals(device: AudioDeviceInfo): Flow<Unit> = callbackFlow {
    val manager = getSystemService(AudioManager::class.java)
    val callback =
        object : AudioDeviceCallback() {
            override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) {
                if (removed.any { it.id == device.id }) {
                    val _ = trySend(Unit)
                }
            }
        }
    manager.registerAudioDeviceCallback(callback, deviceHandler)
    // It can have gone before anybody listened.
    if (manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS).none { it.id == device.id }) {
        val _ = trySend(Unit)
    }
    awaitClose { manager.unregisterAudioDeviceCallback(callback) }
}
