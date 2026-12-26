package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

/** An app without the library for its device, or with one that does not fit. Here there is none at all. */
@OptIn(InternalXvpApi::class)
@RunWith(RobolectricTestRunner::class)
class MissingLibraryTest {

    private val heard = Channel<Any>(Channel.UNLIMITED)

    private val listener =
        object : PlayerEngine.Listener {
            override fun onNews(news: News) {
                val _ = heard.trySend(news)
            }

            override fun onFailed(item: Int, number: Int, error: XvpException) {
                val _ = heard.trySend(Triple(item, number, error.code))
                assertIs<XvpException.NativeLibrary>(error)
            }

            override fun onRecovered(item: Int, error: XvpException) = Unit

            override fun onUseless(news: News.Useless, error: XvpException) = Unit

            override fun onHeld(reason: PauseReason?) = Unit

            override fun onStopped(wish: Int, reason: PauseReason) = Unit

            override fun onAudioDeviceLost() = Unit
        }

    private suspend fun next(): Any = withTimeout(10.seconds) { heard.receive() }

    @Test
    fun nobodyHasFfmpegWithoutTheEngine() {
        assertFalse(Xvp.hasFfmpeg)
        Xvp.warmUp(RuntimeEnvironment.getApplication()) // the first item will say what is missing
    }

    @Test
    fun everyItemFailsAndSaysWhy(): Unit = runBlocking {
        val engine = NativeEngine(RuntimeEnvironment.getApplication(), AudioOptions(), MediaLoader.System)
        engine.start(listener)
        engine.setPlaying(wish = 1, isPlaying = true)
        for (item in 1..2) {
            engine.open(Media("https://example.com/film.mp4"), Opening(item, "https://example.com/film.mp4"))
            assertEquals(Triple(item, item, "native.missing"), next())
            assertEquals(News.Status(item, item, News.Status.Phase.Failed, attempt = 0), next())
        }
        engine.prepare(Media("file:///x.mp4"), Opening(3, "file:///x.mp4"))
        engine.send(Command.Seek(4, 1.seconds))
        assertEquals(News.Status(2, 4, News.Status.Phase.Failed, attempt = 0), next())
        assertEquals(Native.UNKNOWN, engine.position(4))
        assertEquals(PlaybackStatistics(), engine.statistics())
        assertNull(engine.loaded().adPosition)
        engine.close()
        withTimeout(10.seconds) { engine.awaitClosed() }
    }
}
