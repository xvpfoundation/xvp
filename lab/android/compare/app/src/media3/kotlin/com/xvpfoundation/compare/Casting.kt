package com.xvpfoundation.compare

import android.app.Activity
import android.net.http.HttpEngine
import android.os.Build
import android.os.ext.SdkExtensions
import android.view.ViewGroup
import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.HttpEngineDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.mediacodec.MediaCodecSelector
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.PlayerView
import java.util.concurrent.Executors

val casting: Casting = { activity, setup -> Media3(activity, isTuned = setup == "tuned") }

/** As the first page of its documentation shows it, or with what its other pages advise for a fast start. */
private class Media3(private val activity: Activity, private val isTuned: Boolean) : Contestant {
    private lateinit var player: ExoPlayer

    override fun play(place: ViewGroup, addresses: List<String>) {
        val renderers = DefaultRenderersFactory(activity).onEmulator()
        player = if (isTuned) tuned() else ExoPlayer.Builder(activity, renderers).build()
        place.addView(PlayerView(activity).also { it.useController = false; it.player = player })
        player.setMediaItems(addresses.map(MediaItem::fromUri))
        player.playWhenReady = true
        player.prepare()
    }

    /** Each line is a switch that its documentation or its source names for a faster start, seek or next item. */
    @OptIn(UnstableApi::class)
    private fun tuned(): ExoPlayer {
        val load =
            DefaultLoadControl.Builder()
                // The longest and shortest buffer stay as they are. Pictures move once half a second is there.
                .setBufferDurationsMsForStreaming(50_000, 50_000, START_BUFFER, START_BUFFER)
                .setBufferDurationsMsForLocalPlayback(1_000, 50_000, START_BUFFER, START_BUFFER)
                .build()
        val renderers =
            DefaultRenderersFactory(activity)
                .onEmulator()
                .forceEnableMediaCodecAsynchronousQueueing()
                .setEnableMediaCodecVideoRendererDurationToProgressUs(true)
                .experimentalSetEnableMediaCodecVideoRendererPrewarming(true)
                .experimentalSetEnableMediaCodecBufferDecodeOnlyFlag(true)
        val builder = ExoPlayer.Builder(activity, renderers).setLoadControl(load)
        // The network stack that its documentation recommends wherever a device has it.
        if (Build.VERSION.SDK_INT >= 30 && SdkExtensions.getExtensionVersion(Build.VERSION_CODES.S) >= 7) {
            val engine = HttpEngine.Builder(activity).build()
            val network = HttpEngineDataSource.Factory(engine, Executors.newSingleThreadExecutor())
            val sources = DefaultMediaSourceFactory(activity)
            builder.setMediaSourceFactory(sources.setDataSourceFactory(DefaultDataSource.Factory(activity, network)))
        }
        return builder.build().also {
            it.preloadConfiguration = ExoPlayer.PreloadConfiguration(5_000_000L) // the start of the next item
        }
    }

    /**
     * Some emulators offer an H.264 decoder of their own first, and it fails with every film. Media3 gives up then, so
     * there it hears nothing of it. XVP finds that out by itself, and the time that it loses counts. No phone has it.
     */
    @OptIn(UnstableApi::class)
    private fun DefaultRenderersFactory.onEmulator(): DefaultRenderersFactory =
        if (Build.HARDWARE != "ranchu") this
        else setMediaCodecSelector { type, isSecure, isTunneled ->
            MediaCodecSelector.DEFAULT.getDecoderInfos(type, isSecure, isTunneled).filterNot { "goldfish" in it.name }
        }

    override fun pause() = player.pause()

    override fun resume() = player.play()

    override fun seekTo(milliseconds: Long) = player.seekTo(milliseconds)

    override fun next() = player.seekToNextMediaItem()

    @OptIn(UnstableApi::class)
    override fun words(): String {
        val pictures = player.videoDecoderCounters
        pictures?.ensureUpdated()
        val error = player.playerError?.errorCodeName
        return "state ${player.playbackState} at ${player.currentPosition} ms, error $error, " +
            "shown ${pictures?.renderedOutputBufferCount}, dropped ${pictures?.droppedBufferCount}, " +
            "buffered ${player.totalBufferedDuration} ms, format ${player.videoFormat?.height}"
    }

    private companion object {
        /** In milliseconds. */
        const val START_BUFFER = 500
    }
}
