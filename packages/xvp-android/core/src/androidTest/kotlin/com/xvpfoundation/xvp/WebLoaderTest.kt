package com.xvpfoundation.xvp

import android.content.Context
import android.net.TrafficStats
import android.os.Build
import android.util.Log
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.io.IOException
import java.net.CookieHandler
import java.net.CookieManager
import java.net.ServerSocket
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.security.KeyStore
import java.util.concurrent.TimeUnit
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import kotlin.random.Random
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.measureTime
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import mockwebserver3.SocketEffect
import okhttp3.Protocol
import okio.Buffer
import okio.GzipSink
import okio.buffer
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.runner.RunWith
import org.junit.runners.Parameterized

/** Both HTTP stacks have to say the same about a server. */
@RunWith(Parameterized::class)
class WebLoaderTest(private val name: String) {

    @get:Rule val strict = StrictRule()

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val loader = WebLoader(context, if (name == MODERN) modern(context) else UrlConnectionStack)
    private val server = MockWebServer()
    private val bytes = Random(1).nextBytes(3_000_000)

    @BeforeTest
    fun open() = server.start()

    @AfterTest
    fun close() {
        CookieHandler.setDefault(null)
        server.close()
    }

    private fun at(path: String): String = server.url(path).toString()

    private fun load(request: MediaRequest, loader: MediaLoader = this.loader): Answer = runBlocking {
        withTimeout(20.seconds) { loader.take(request) }
    }

    private fun answer(status: Int = 200, vararg headers: Pair<String, String>, body: String = "") {
        val response = MockResponse.Builder().code(status).body(body)
        headers.forEach { (name, value) -> response.addHeader(name, value) }
        server.enqueue(response.build())
    }

    private fun answer(body: Buffer, change: MockResponse.Builder.() -> Unit = {}) =
        server.enqueue(MockResponse.Builder().body(body).apply(change).build())

    private fun media() = Buffer().write(bytes)

    private fun asked(): RecordedRequest = assertNotNull(server.takeRequest(1, TimeUnit.SECONDS), "nobody asked")

    @Test
    fun aFileArrivesAsItIs() {
        answer(media()) { addHeader("ETag", "\"7\"") }
        val answer = load(MediaRequest(at("/film.mp4"), headers = mapOf("X-Token" to "1")))
        assertEquals(200, answer.status)
        assertEquals("3000000", answer.header("content-length"))
        assertEquals("\"7\"", answer.header("etag"))
        assertNull(answer.uri)
        assertContentEquals(bytes, answer.bytes)
        val request = asked()
        assertEquals("GET", request.method)
        assertEquals("1", request.headers["X-Token"])
        // The newer stack lets nobody else decide this.
        assertEquals(if (name == MODERN) "gzip, deflate" else "identity", request.headers["Accept-Encoding"])
        assertNull(request.headers["Cache-Control"])
    }

    @Test
    fun thePlayerGetsPiecesFromTheThreadOfTheNetworkWhileItHasRoom() {
        fun load(takes: (piece: Int) -> Boolean): Answer {
            answer(media())
            return runBlocking { withTimeout(20.seconds) { loader.take(MediaRequest(at("/film.mp4")), takes = takes) } }
        }
        val eager = load { true }
        assertContentEquals(bytes, eager.bytes)
        if (name == MODERN) assertEquals(0, eager.pieces) else assertTrue(eager.pieces > 0)
        // It is full now and then, and nothing gets lost or comes twice.
        val full = load { it % 3 != 0 }
        assertContentEquals(bytes, full.bytes)
        assertTrue(full.pieces > 0)
    }

    @Test
    fun aPartArrivesWithItsPlace() {
        answer(206, "Content-Range" to "bytes 5-7/100", body = "abc")
        val answer = load(MediaRequest(at("/film.mp4"), range = 5L..7L, skipsCache = true))
        assertEquals(206, answer.status)
        assertEquals("bytes 5-7/100", answer.header("content-range"))
        assertEquals("abc", answer.text)
        val request = asked()
        assertEquals("bytes=5-7", request.headers["Range"])
        assertEquals("identity", request.headers["Accept-Encoding"])
        assertEquals("no-cache", request.headers["Cache-Control"])
    }

    @Test
    fun whatIsPackedArrivesUnpackedAndHasNoLength() {
        val text = "#EXTM3U\n".repeat(1000)
        val packed = Buffer()
        GzipSink(packed).buffer().use { it.writeUtf8(text) }
        // Some servers do this without having been asked.
        for (purpose in listOf(RequestPurpose.Manifest, RequestPurpose.Media)) {
            answer(packed.copy()) { addHeader("Content-Encoding", "gzip") }
            val answer = load(MediaRequest(at("/live.m3u8"), purpose))
            assertEquals(text, answer.text)
            assertNull(answer.header("content-length"))
            assertNull(answer.header("content-encoding"))
        }
        assertTrue("gzip" in asked().headers["Accept-Encoding"].orEmpty())
    }

    @Test
    fun errorsAreAnswers() {
        answer(404, body = "not here")
        answer(503, "Retry-After" to "7")
        answer(401, "WWW-Authenticate" to "Basic realm=\"films\"")
        assertEquals("not here", load(MediaRequest(at("/1"))).also { assertEquals(404, it.status) }.text)
        assertEquals("7", load(MediaRequest(at("/2"))).also { assertEquals(503, it.status) }.header("retry-after"))
        assertEquals(401, load(MediaRequest(at("/3"))).status)
        assertEquals(3, server.requestCount)
    }

    @Test
    fun aHeadHasNoBody() {
        server.enqueue(MockResponse.Builder().setHeader("Content-Length", 4711).build())
        val answer = load(MediaRequest(at("/clock"), isHeadOnly = true))
        assertEquals("HEAD", asked().method)
        assertEquals("4711", answer.header("content-length"))
        assertEquals(0, answer.bytes.size)
    }

    @Test
    fun aBodyIsPosted() {
        answer(body = "key")
        val body = Random(2).nextBytes(100_000)
        assertEquals("key", load(MediaRequest(at("/key"), RequestPurpose.Key, body = body)).text)
        val request = asked()
        assertEquals("POST", request.method)
        assertEquals("application/octet-stream", request.headers["Content-Type"])
        assertContentEquals(body, assertNotNull(request.body).toByteArray())
    }

    // Redirects.

    @Test
    fun aRedirectOnTheSameServerKeepsEverything() {
        answer(302, "Location" to "/b?x=1", body = "moved")
        answer(301, "Location" to "c")
        answer(body = "here")
        val answer = load(MediaRequest(at("/a/film"), headers = mapOf("X-Token" to "1"), range = 0L..3L))
        assertEquals("here", answer.text)
        assertEquals(at("/c"), answer.uri)
        val requests = List(3) { asked() }
        assertEquals(listOf("/a/film", "/b?x=1", "/c"), requests.map { it.target })
        assertTrue(requests.all { it.headers["X-Token"] == "1" && it.headers["Range"] == "bytes=0-3" })
    }

    @Test
    fun anotherServerLearnsNothing() {
        val other = MockWebServer()
        other.start()
        val target = other.url("/film").toString()
        other.enqueue(MockResponse(body = "there"))
        other.enqueue(MockResponse(body = "there"))
        val headers = mapOf("Authorization" to "secret", "CMCD-Request" to "bl=1", "Icy-MetaData" to "1")
        val request = MediaRequest(at("/film"), headers = headers, range = 0L..9L)
        answer(307, "Location" to target)
        assertEquals(target, load(request).uri)
        val second = assertNotNull(other.takeRequest(1, TimeUnit.SECONDS))
        assertNull(second.headers["Authorization"])
        assertEquals("bl=1", second.headers["CMCD-Request"])
        assertEquals("1", second.headers["Icy-MetaData"])
        assertEquals("bytes=0-9", second.headers["Range"])
        // The app is asked about the other server, too.
        answer(307, "Location" to target)
        val asked = mutableListOf<String>()
        val prepared = loader.preparing {
            asked += it.uri
            it.copy(headers = it.headers + ("X-Token" to asked.size.toString()))
        }
        assertEquals("there", load(request, prepared).text)
        assertEquals(listOf(at("/film"), target), asked)
        assertEquals("2", assertNotNull(other.takeRequest(1, TimeUnit.SECONDS)).headers["X-Token"])
        other.close()
    }

    @Test
    fun aPostBecomesAGetUnlessTheServerWantsItAgain() {
        answer(303, "Location" to "/b")
        answer(body = "1")
        answer(308, "Location" to "/d")
        answer(body = "2")
        for (path in listOf("/a", "/c")) {
            val _ = load(MediaRequest(at(path), RequestPurpose.Key, body = byteArrayOf(1, 2)))
        }
        assertEquals(listOf("POST", "GET", "POST", "POST"), List(4) { asked().method })
    }

    @Test
    fun aCircleEnds() {
        server.dispatcher =
            object : Dispatcher() {
                override fun dispatch(request: RecordedRequest): MockResponse =
                    MockResponse.Builder().code(302).addHeader("Location", request.target).build()
            }
        assertFailsWith<XvpException.Network> { val _ = load(MediaRequest(at("/a"))) }
        assertEquals(21, server.requestCount)
    }

    @Test
    fun anAnswerWithoutAPlaceIsNoRedirect() {
        answer(302, body = "where?")
        assertEquals(302, load(MediaRequest(at("/a"))).status)
    }

    // What can go wrong.

    @Test
    fun aServerThatIsNotThereIsALostConnection() {
        // This one is ours, and not of the loader. It has a tag, so that the strict rule can tell them apart.
        TrafficStats.setThreadStatsTag(1)
        val port = ServerSocket(0).use { it.localPort }
        TrafficStats.clearThreadStatsTag()
        assertFailsWith<IOException> { val _ = load(MediaRequest("http://127.0.0.1:$port/")) }
    }

    @Test
    fun aConnectionThatEndsTooEarlyIsLost() {
        answer(media()) { onResponseBody(SocketEffect.CloseSocket()) }
        assertFailsWith<IOException> { val _ = load(MediaRequest(at("/film.mp4"))) }
    }

    @Test
    fun aSilentServerHasSoMuchTimeAndNoMore() {
        answer(Buffer()) { onResponseStart(SocketEffect.Stall) }
        val passed = measureTime {
            val error = assertFailsWith<IOException> { val _ = load(MediaRequest(at("/a"), timeout = 1.seconds)) }
            assertIs<SocketTimeoutException>(error)
        }
        assertTrue(passed in 900.milliseconds..3.seconds, "$passed")
    }

    @Test
    fun onlyTheSilenceCounts() {
        // Two seconds in all, with a piece every half of a second.
        answer(Buffer().write(bytes, 0, 100_000)) { throttleBody(25_000, 500, TimeUnit.MILLISECONDS) }
        val answer = load(MediaRequest(at("/a"), timeout = 1.seconds))
        assertContentEquals(bytes.copyOf(100_000), answer.bytes)
    }

    /** The thread that waits for timeouts sleeps on. A film has hundreds of pieces a second while it loads. */
    @Test
    fun aPieceWakesNoClock(): Unit = runBlocking {
        answer(media())
        val keeper = launch(Dispatchers.Default) { delay(1.hours) } // or the thread goes when it has nothing to do
        delay(100.milliseconds)
        val before = clockWakes()
        val pieces = loader.take(MediaRequest(at("/film.mp4"))).pieces
        val wakes = clockWakes() - before
        keeper.cancel()
        Log.i("XVPTest", "$name: the clock woke up $wakes times for $pieces pieces")
        assertTrue(pieces > 20 && wakes < pieces / 4, "$wakes for $pieces")
    }

    /** How often the threads with timeouts of coroutines have slept. */
    private fun clockWakes(): Long =
        File("/proc/self/task").listFiles().orEmpty().filter { File(it, "comm").readText().trim() == "DefaultExecutor" }.sumOf { task ->
            val line = File(task, "status").readLines().first { it.startsWith("voluntary_ctxt_switches") }
            line.substringAfter(':').trim().toLong()
        }

    @Test
    fun whoeverCancelsDoesNotWait(): Unit = runBlocking {
        // Once before the answer, and once in the middle of it.
        answer(Buffer()) { onResponseStart(SocketEffect.Stall) }
        val first = launch(Dispatchers.Default) { val _ = loader.take(MediaRequest(at("/a"))) }
        val _ = asked()
        val passed = measureTime { withTimeout(5.seconds) { first.cancelAndJoin() } }
        answer(media()) { throttleBody(100_000, 1, TimeUnit.SECONDS) }
        val begun = CompletableDeferred<Unit>()
        val second = launch(Dispatchers.Default) { val _ = loader.take(MediaRequest(at("/b"))) { begun.complete(Unit) } }
        begun.await()
        val later = measureTime { withTimeout(5.seconds) { second.cancelAndJoin() } }
        Log.i("XVPTest", "$name: cancelled after $passed and $later")
        assertTrue(maxOf(passed, later) < 300.milliseconds, "$passed, $later")
    }

    @Test
    fun manyRequestsRunAtOnce(): Unit = runBlocking {
        server.dispatcher =
            object : Dispatcher() {
                override fun dispatch(request: RecordedRequest): MockResponse =
                    MockResponse.Builder()
                        .body(media())
                        .headersDelay(300, TimeUnit.MILLISECONDS)
                        .build()
            }
        val passed = measureTime {
            withTimeout(20.seconds) {
                val answers = List(12) { async(Dispatchers.Default) { loader.take(MediaRequest(at("/$it"))) } }.awaitAll()
                answers.forEach { assertContentEquals(bytes, it.bytes) }
            }
        }
        Log.i("XVPTest", "$name: 12 files with 36 MB took $passed")
    }

    @Test
    fun aServerWithoutEncryptionIsRefusedIfTheAppSaysSo() {
        val error = assertFailsWith<XvpException.Blocked> { val _ = load(MediaRequest("http://encrypted.example/")) }
        assertEquals(AccessProblem.ClearText, error.problem)
    }

    @Test
    fun theNetworkAtHomeNeedsAPermission() {
        assumeTrue(Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN)
        // This is the computer that the emulator runs on.
        for (host in listOf("10.0.2.2", "224.0.0.1")) {
            val error = assertFailsWith<XvpException.Blocked> { val _ = load(MediaRequest("http://$host:9/")) }
            assertEquals(AccessProblem.LocalNetwork, error.problem)
        }
    }

    @Test
    fun onlyTheWebHasServers() {
        for (address in listOf("rtsp://127.0.0.1/a", "film.mp4", "http:///a", "")) {
            assertFailsWith<XvpException.Network>(address) { val _ = load(MediaRequest(address)) }
        }
    }

    @Test
    fun aPortThatBrowsersAvoidWorks() {
        val other = MockWebServer()
        other.start(10080)
        other.enqueue(MockResponse(body = "home"))
        assertEquals("home", load(MediaRequest(other.url("/").toString())).text)
        other.close()
    }

    // Who asks.

    @Test
    fun cookiesOfTheAppGoAlong() {
        CookieHandler.setDefault(CookieManager())
        answer(headers = arrayOf("Set-Cookie" to "seat=7; Path=/"))
        answer(body = "a")
        val _ = load(MediaRequest(at("/login")))
        val _ = load(MediaRequest(at("/film")))
        assertNull(asked().headers["Cookie"])
        assertEquals("seat=7", asked().headers["Cookie"])
    }

    @Test
    fun aNameAndAPasswordInTheAddressWork() {
        answer(body = "camera")
        val address = server.url("/a").newBuilder().username("me@home").password("p:w").build().toString()
        val answer = load(MediaRequest(address))
        assertEquals("camera", answer.text)
        assertNull(answer.uri)
        assertEquals("Basic bWVAaG9tZTpwOnc=", asked().headers["Authorization"])
    }

    @Test
    fun anEncryptedServerWorks() {
        // The test server itself does not work with the encryption of Android 8.
        assumeTrue(Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q)
        server.serveEncrypted()
        answer(media())
        val answer = load(MediaRequest(at("/film.mp4")))
        assertContentEquals(bytes, answer.bytes)
        val request = asked()
        Log.i("XVPTest", "$name: ${request.version}")
        if (name == MODERN) assertEquals("HTTP/2", request.version)
    }

    @Test
    fun aServerThatNobodyKnowsIsRefusedAtOnce() {
        server.serveEncrypted()
        answer(body = "secret")
        // The certificate is for the name, and not for the number.
        val address = at("/").replace("localhost", "127.0.0.1")
        val error = assertFailsWith<XvpException.Network> { val _ = load(MediaRequest(address)) }
        assertIs<IOException>(error.cause)
    }

    companion object {
        private const val MODERN = "HttpEngine"
        private var modern: HttpStack? = null

        @JvmStatic
        @Parameterized.Parameters(name = "{0}")
        fun stacks(): List<String> {
            val context = InstrumentationRegistry.getInstrumentation().targetContext
            return listOf("HttpURLConnection") + if (context.mayUseHttpEngine()) listOf(MODERN) else emptyList()
        }

        /** One for all tests, as in an app. */
        private fun modern(context: Context): HttpStack = modern ?: HttpEngineStack(context, memory = null).also { modern = it }
    }
}

/** With HTTP/2 for whoever knows it, and a certificate that the app of the tests trusts. */
internal fun MockWebServer.serveEncrypted() {
    val password = "localhost".toCharArray()
    val keys = KeyStore.getInstance("PKCS12")
    InstrumentationRegistry.getInstrumentation().context.assets.open("localhost.p12").use { keys.load(it, password) }
    val managers = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm()).apply { init(keys, password) }
    val tls = SSLContext.getInstance("TLS").apply { init(managers.keyManagers, null, null) }
    useHttps(tls.socketFactory)
    protocols = listOf(Protocol.HTTP_2, Protocol.HTTP_1_1)
}

/** What came from a [MediaLoader]. */
internal class Answer(
    val status: Int,
    val headers: Map<String, String>,
    val uri: String?,
    val bytes: ByteArray,
    /** In so many the bytes came to [MediaSink.write]. */
    val pieces: Int = 0,
) {
    val text: String
        get() = bytes.decodeToString()

    fun header(name: String): String? = headers.entries.firstOrNull { it.key.equals(name, ignoreCase = true) }?.value
}

/** Loads all of it. [onBegin] runs before the first byte, and [takes] says which pieces the sink takes at once. */
@OptIn(InternalXvpApi::class)
internal suspend fun MediaLoader.take(
    request: MediaRequest,
    takes: (piece: Int) -> Boolean = { false },
    onBegin: () -> Unit = {},
): Answer {
    val all = Buffer()
    var pieces = 0
    var offers = 0
    var head: Answer? = null
    val sink =
        object : EagerSink {
            override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) {
                check(head == null) { "two answers" }
                head = Answer(status, headers, uri, byteArrayOf())
                onBegin()
            }

            override suspend fun write(bytes: ByteBuffer) {
                check(head != null) { "no answer yet" }
                val _ = all.write(bytes)
                pieces++
            }

            override fun offer(bytes: ByteBuffer): Boolean {
                check(head != null) { "no answer yet" }
                return takes(offers++).also { if (it) all.write(bytes) }
            }
        }
    load(request, sink)
    val answer = checkNotNull(head) { "no answer" }
    return Answer(answer.status, answer.headers, answer.uri, all.readByteArray(), pieces)
}
