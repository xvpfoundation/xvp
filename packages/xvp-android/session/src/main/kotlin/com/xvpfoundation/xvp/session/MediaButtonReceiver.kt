package com.xvpfoundation.xvp.session

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.view.KeyEvent

/** Takes the "play" of a headset while the app is not running, and brings back what played last. */
internal class MediaButtonReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MEDIA_BUTTON) return
        intent.key?.let { context.library()?.session?.controller?.dispatchMediaButtonEvent(it) }
    }
}

/** The key that somebody has pressed on a headset. */
internal val Intent.key: KeyEvent?
    get() =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            getParcelableExtra(Intent.EXTRA_KEY_EVENT, KeyEvent::class.java)
        } else {
            @Suppress("DEPRECATION") getParcelableExtra(Intent.EXTRA_KEY_EVENT)
        }
