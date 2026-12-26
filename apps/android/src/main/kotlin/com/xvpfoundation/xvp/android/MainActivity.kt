package com.xvpfoundation.xvp.android

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** The only activity. It hears what other apps send, and all else is in [App]. */
class MainActivity : ComponentActivity() {

    /** What another app wants to be played, until it is open. */
    private var sent by mutableStateOf<Intent?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // After a rotation, or from the list of recent apps, Android shows the same intent once more.
        val isOld = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        if (savedInstanceState == null && !isOld) sent = intent
        val app = application as PlayerApplication
        setContent { AppTheme { App(app.library, app.downloads, sent, onOpened = { sent = null }, app.newPlayer) } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        sent = intent
    }
}
