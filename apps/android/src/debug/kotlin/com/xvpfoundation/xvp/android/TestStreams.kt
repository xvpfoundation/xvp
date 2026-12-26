package com.xvpfoundation.xvp.android

import com.xvpfoundation.xvp.Media

/** What `npm run streams` serves on the computer, see README.md. */
val TestStreams =
    listOf(
        Media("http://127.0.0.1:5184/master.m3u8", title = "HLS on demand"),
        Media("http://127.0.0.1:5184/live.m3u8", title = "Live HLS"),
        Media("http://127.0.0.1:5184/channel.ts", title = "MPEG transport stream"),
    )
