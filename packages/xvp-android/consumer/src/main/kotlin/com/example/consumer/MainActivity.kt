package com.example.consumer

import android.os.Bundle
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.lifecycle.lifecycleScope
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.ui.XvpPlayerView
import kotlinx.coroutines.launch

/** Opens a player and shows it. `adb logcat -s Consumer` tells how that goes. */
class MainActivity : ComponentActivity() {

    private lateinit var player: XvpPlayer

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        player = XvpPlayer(this, onEvent = { Log.i("Consumer", "$it") })
        setContentView(R.layout.main)
        findViewById<XvpPlayerView>(R.id.player).player = player
        lifecycleScope.launch { player.state.collect { Log.i("Consumer", "${it.status}, ready: ${it.isReady}") } }
        player.play(Media("file:///android_asset/Clip.mp4", title = "A clip"))
    }

    override fun onDestroy() {
        player.close()
        super.onDestroy()
    }
}
