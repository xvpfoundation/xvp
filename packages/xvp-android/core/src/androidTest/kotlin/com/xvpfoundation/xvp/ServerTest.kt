package com.xvpfoundation.xvp

import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import kotlin.time.measureTime
import kotlinx.coroutines.runBlocking
import mockwebserver3.MockResponse
import mockwebserver3.SocketEffect
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** What an engine makes of servers that have trouble. The screen has no place for pictures, so there is only the sound. */
@RunWith(AndroidJUnit4::class)
class ServerTest {

    /** Without a screen of the app nobody would see it, and nothing would play. */
    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(StageRule())

    private val server = MediaServer()
    private lateinit var player: TestPlayer

    private fun play(uri: String, loader: MediaLoader = MediaLoader.System) {
        player = TestPlayer(loader = loader)
        player.open(uri)
    }

    @AfterTest
    fun close(): Unit = runBlocking {
        player.close()
        player.engine.awaitClosed()
        server.close()
    }

    /** Waits for the end of the item, which has to be a failure. */
    private suspend fun awaitFailure(): XvpException {
        val heard = player.awaitPhase(News.Status.Phase.Failed, patience = 40.seconds)
        return checkNotNull(heard.failure)
    }

    @Test
    fun aServerWithoutTheMediaIsHttp404(): Unit = runBlocking {
        play(server.at("stream/nothing.m3u8"))
        val manifest = assertIs<XvpException.Http>(awaitFailure())
        assertEquals(404 to RequestPurpose.Manifest, manifest.status to manifest.purpose)
        player.open(server.at("nothing.mp4"))
        val film = assertIs<XvpException.Http>(awaitFailure())
        assertEquals(404 to RequestPurpose.Media, film.status to film.purpose)
        // The next item does not suffer from that.
        player.open(server.at("Clip.mp4"))
        player.awaitPhase(News.Status.Phase.Playing)
        assertNull(player.now.failure)
    }

    @Test
    fun aFilmPlaysWithThePrivateLoaderAfterAWarmUp(): Unit = runBlocking {
        Xvp.warmUp(InstrumentationRegistry.getInstrumentation().targetContext, MediaLoader.Private)
        play(server.at("Clip.mp4"), MediaLoader.Private)
        player.awaitPhase(News.Status.Phase.Playing)
    }

    @Test
    fun aServerThatIsBusyGetsTheTimeThatItAsksFor(): Unit = runBlocking {
        val refusals = AtomicInteger(2)
        server.trouble = { request ->
            MockResponse.Builder().code(503).addHeader("Retry-After", "1").build().takeIf {
                request.name == "Clip.mp4" && refusals.getAndDecrement() > 0
            }
        }
        val waited = measureTime {
            play(server.at("Clip.mp4"))
            player.awaitPhase(News.Status.Phase.Playing)
        }
        assertTrue(waited > 2.seconds, "$waited")
    }

    @Test
    fun aServerThatStaysBusyIsHttp503(): Unit = runBlocking {
        server.trouble = { MockResponse.Builder().code(503).addHeader("Retry-After", "120").build() }
        play(server.at("stream/master.m3u8"))
        val error = assertIs<XvpException.Http>(awaitFailure())
        assertEquals(503 to 120.seconds, error.status to error.retryAfter)
    }

    @Test
    fun aRefusedTokenIsRenewed(): Unit = runBlocking {
        server.trouble = { request ->
            MockResponse(code = 401).takeIf { request.headers["Authorization"] != "Bearer new" }
        }
        val renewals = AtomicInteger()
        val loader =
            MediaLoader.System.preparing { request ->
                if (request.wasRefused) renewals.incrementAndGet()
                val token = if (renewals.get() > 0) "new" else "old"
                request.copy(headers = request.headers + ("Authorization" to "Bearer $token"))
            }
        play(server.at("stream/master.m3u8"), loader)
        player.awaitPhase(News.Status.Phase.Playing)
        assertEquals(1, renewals.get())
    }

    @Test
    fun aViewerWithoutARightIsHttp401(): Unit = runBlocking {
        server.trouble = { MockResponse(code = 401) }
        play(server.at("stream/master.m3u8"))
        assertEquals(401, assertIs<XvpException.Http>(awaitFailure()).status)
    }

    @Test
    fun aRedirectedStreamHasItsPartsAtTheNewPlace(): Unit = runBlocking {
        server.trouble = { request ->
            MockResponse.Builder().code(302).addHeader("Location", server.at("stream/master.m3u8")).build().takeIf {
                request.name == "today"
            }
        }
        play(server.at("news/today"))
        player.awaitPhase(News.Status.Phase.Playing)
        assertTrue(server.requests.all { it.name == "today" || it.url.encodedPath.startsWith("/stream/") })
    }

    @Test
    fun aFilmGoesOnWhereTheConnectionBroke(): Unit = runBlocking {
        val breaks = AtomicInteger(3)
        server.trouble = { request ->
            val answer = server.answer(request).newBuilder().throttleBody(64_000, 50, TimeUnit.MILLISECONDS)
            if (breaks.getAndDecrement() > 0) answer.onResponseBody(SocketEffect.ShutdownConnection)
            answer.build()
        }
        play(server.at("Clip.mp4"))
        player.awaitPhase(News.Status.Phase.Ended, patience = 20.seconds)
        assertNull(player.now.failure)
        val starts = server.requests.map { it.first }
        Log.i("XVPTest", "asked from $starts")
        assertTrue(starts.any { it > 0 }, "$starts")
    }

    @Test
    fun aSlowServerMakesTheViewerWaitButNotFail(): Unit = runBlocking {
        server.trouble = { request ->
            // Slower than the clip plays: 80 kB for each second.
            server.answer(request).newBuilder().throttleBody(8_000, 100, TimeUnit.MILLISECONDS).build().takeIf {
                request.name == "Clip.mp4"
            }
        }
        play(server.at("Clip.mp4"))
        player.awaitPhase(News.Status.Phase.Playing)
        player.awaitPhase(News.Status.Phase.Ended, patience = 30.seconds)
        assertNull(player.now.failure)
    }

    @Test
    fun whatIsThereIsPlayedWhileAServerIsAway(): Unit = runBlocking {
        val isBack = AtomicBoolean()
        server.trouble = { request ->
            val isAway = request.isForLater && !isBack.get()
            MockResponse.Builder().onResponseStart(SocketEffect.CloseSocket()).build().takeIf { isAway }
        }
        play(server.at("stream/master.m3u8"))
        player.awaitPhase(News.Status.Phase.Playing)
        player.await("waiting") { phase != News.Status.Phase.Playing }
        val position = checkNotNull(player.position)
        // The film has 4 s of it. The clock stands before the sound device runs dry, and some devices take it long ahead.
        assertTrue(position > 3.5.seconds, "$position")
        player.awaitPhase(News.Status.Phase.Reconnecting)
        isBack.set(true)
        player.awaitPhase(News.Status.Phase.Playing)
        player.awaitPosition(position + 1.seconds)
        assertNull(player.now.failure)
    }

    @Test
    fun aBackupTakesOver(): Unit = runBlocking {
        server.trouble = { request -> MockResponse(code = 500).takeIf { "/broken/" in request.url.encodedPath } }
        player = TestPlayer()
        player.open(Media(server.at("broken/master.m3u8"), backups = listOf(server.at("stream/master.m3u8"))))
        player.awaitPhase(News.Status.Phase.Playing, patience = 30.seconds)
        assertNull(player.now.failure)
    }

    @Test
    fun aSilentServerIsATimeout(): Unit = runBlocking {
        server.trouble = { MockResponse.Builder().onResponseStart(SocketEffect.Stall).build() }
        play(server.at("Clip.mp4"))
        val patience = measureTime {
            val heard = player.awaitPhase(News.Status.Phase.Failed, patience = 100.seconds)
            assertTrue(assertIs<XvpException.Network>(heard.failure).isTimeout)
        }
        Log.i("XVPTest", "A silent server fails after $patience")
    }

    @Test
    fun nobodyAtTheAddressIsANetworkError(): Unit = runBlocking {
        play("http://127.0.0.1:9/film.mp4")
        assertIs<XvpException.Network>(awaitFailure())
        player.open("http://nowhere.invalid/film.mp4")
        assertIs<XvpException.Network>(awaitFailure())
    }

    @Test
    fun whatTheAppRefusesIsNotTriedAgain(): Unit = runBlocking {
        val calls = AtomicInteger()
        play(server.at("Clip.mp4")) { _, _ ->
            calls.incrementAndGet()
            error("This viewer has not paid")
        }
        val error = assertIs<XvpException.Blocked>(awaitFailure())
        assertEquals(AccessProblem.RefusedByApp, error.problem)
        assertEquals("This viewer has not paid", error.cause?.message)
        assertEquals(1, calls.get())
    }
}
