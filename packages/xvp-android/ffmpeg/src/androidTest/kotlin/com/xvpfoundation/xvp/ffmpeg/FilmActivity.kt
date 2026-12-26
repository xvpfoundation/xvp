package com.xvpfoundation.xvp.ffmpeg

import android.app.Activity
import android.os.Bundle
import android.view.WindowManager
import com.xvpfoundation.xvp.XvpVideoView

/** A screen with nothing but a video. */
class FilmActivity : Activity() {

    lateinit var view: XvpVideoView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        view = XvpVideoView(this)
        setContentView(view)
    }
}
