package com.xvpfoundation.xvp

import java.io.IOException
import java.net.SocketTimeoutException
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.days
import kotlin.time.Duration.Companion.seconds

class ProblemsTest {

    private val trouble = Trouble(isLocal = false)

    private inline fun <reified T : XvpException> explain(kind: Problem.Kind, vararg details: String, on: Trouble = trouble): T =
        assertIs<T>(on.explain(Problem(kind, details = details.asList())))

    @Test
    fun aLostConnectionHasItsCause() {
        assertNull(explain<XvpException.Network>(Problem.Kind.Network).cause)
        val error = IOException("reset")
        trouble.lost(error)
        val lost = explain<XvpException.Network>(Problem.Kind.Network)
        assertSame(error, lost.cause)
        assertFalse(lost.isTimeout)
        assertTrue(explain<XvpException.Network>(Problem.Kind.Timeout).isTimeout)
    }

    @Test
    fun anAnswerOfAServerSaysWhatWasAskedFor() {
        trouble.answered(404, RequestPurpose.Subtitles)
        trouble.answered(403, RequestPurpose.Key)
        val refused = assertIs<XvpException.Http>(trouble.explain(Problem(Problem.Kind.Http, 403, 3.seconds)))
        assertEquals(403, refused.status)
        assertEquals(RequestPurpose.Key, refused.purpose)
        assertEquals(3.seconds, refused.retryAfter)
        val other = assertIs<XvpException.Http>(trouble.explain(Problem(Problem.Kind.Http, 500)))
        assertEquals(RequestPurpose.Media, other.purpose)
    }

    @Test
    fun whatTheLoaderThrowsArrives() {
        val error = XvpException.Blocked(AccessProblem.ClearText)
        trouble.refused(error)
        assertSame(error, trouble.explain(Problem(Problem.Kind.Refused)))
    }

    @Test
    fun aLoaderThatThrowsHasLostTheConnectionOrRefuses() {
        val timeout = SocketTimeoutException()
        assertEquals(Command.Cause.Timeout, trouble.thrown(timeout))
        assertSame(timeout, explain<XvpException.Network>(Problem.Kind.Timeout).cause)
        val reset = IOException("reset")
        assertEquals(Command.Cause.Lost, trouble.thrown(reset))
        assertSame(reset, explain<XvpException.Network>(Problem.Kind.Network).cause)

        val refusal = XvpException.Blocked(AccessProblem.ClearText)
        assertEquals(Command.Cause.Refused, trouble.thrown(refusal))
        assertSame(refusal, explain<XvpException.Blocked>(Problem.Kind.Refused))
        val mistake = IllegalStateException("no token")
        assertEquals(Command.Cause.Refused, trouble.thrown(mistake))
        val refused = explain<XvpException.Blocked>(Problem.Kind.Refused)
        assertEquals(AccessProblem.RefusedByApp, refused.problem)
        assertSame(mistake, refused.cause)
    }

    @Test
    fun aFileThatRustCannotReadIsAProblemOfTheDisk() {
        val _ = explain<XvpException.Storage>(Problem.Kind.Refused, on = Trouble(isLocal = true))
        val _ = explain<XvpException.Network>(Problem.Kind.Refused)
    }

    @Test
    fun whatNobodyDecodesHasAName() {
        for (kind in listOf(Problem.Kind.Decoder, Problem.Kind.Quality, Problem.Kind.Feature)) {
            assertEquals(listOf("video/x-old", "b"), explain<XvpException.Unsupported>(kind, "video/x-old", "b").missing)
        }
    }

    @Test
    fun anErrorSaysThatTheAddOnWouldHelp() {
        for (needsFfmpeg in listOf(true, false)) {
            val problem = Problem(Problem.Kind.Decoder, details = listOf("video/x-old"), needsFfmpeg = needsFfmpeg)
            assertEquals(needsFfmpeg, assertIs<XvpException.Unsupported>(trouble.explain(problem)).playsWithFfmpeg)
        }
    }

    @Test
    fun aDecoderThatGaveUpIsNoDamage() {
        assertEquals("no index, 7", explain<XvpException.Damaged>(Problem.Kind.Media, "no index", "7").detail)
        val broken = XvpException.Output("c2.one", "-1010")
        trouble.broken(broken)
        assertSame(broken, trouble.explain(Problem(Problem.Kind.Media)))
        assertEquals("why", explain<XvpException.Internal>(Problem.Kind.Other, "why").detail)
    }

    // What servers say.

    private fun reply(vararg headers: Pair<String, String>, now: Duration = 100.days) =
        reply(200, headers.toMap(), "https://a.example/", now)

    @Test
    fun headersHaveAnyCase() {
        val reply =
            reply(
                "content-length" to "12",
                "CONTENT-RANGE" to "bytes 0-11/40",
                "Etag" to "\"a\"",
                "Date" to "Thu, 24 Dec 2026 19:00:00 GMT",
            )
        assertEquals(
            Reply(200, 12, "bytes 0-11/40", "\"a\"", "Thu, 24 Dec 2026 19:00:00 GMT", null, "https://a.example/"),
            reply,
        )
    }

    @Test
    @OptIn(InternalXvpApi::class)
    fun aLoaderCanSayThatItHasTheAnswerOnThisDevice() {
        assertEquals(listOf(true, false), listOf(reply(NEARBY to "yes"), reply()).map { it.isNearby })
    }

    @Test
    fun aStrangeLengthIsNone() {
        assertNull(reply("Content-Length" to "-1").length)
        assertNull(reply("Content-Length" to "12, 12").length)
    }

    @Test
    fun aRadioStationSaysWhatItIs() {
        val reply = reply("icy-name" to "Radio", "Icy-MetaInt" to "16000")
        assertEquals("Radio" to 16_000, reply.station to reply.interval)
        assertNull(reply("icy-metaint" to "0").interval)
        assertNull(reply("icy-metaint" to "often").interval)
    }

    @Test
    fun aServerSaysHowLongToWait() {
        assertEquals(7.seconds, reply("Retry-After" to "7").wait)
        assertEquals(1.days, reply("Retry-After" to "99999999999").wait)
        assertEquals(Duration.ZERO, reply("Retry-After" to "-5").wait)
        assertNull(reply("Retry-After" to "soon").wait)
    }

    @Test
    fun aServerSaysUntilWhenToWait() {
        val until = "Retry-After" to "Thu, 24 Dec 2026 19:00:30 GMT"
        // Its own clock counts, if it tells the time.
        assertEquals(30.seconds, reply(until, "Date" to "Thu, 24 Dec 2026 19:00:00 GMT").wait)
        val now = (1_798_138_830 - 10).seconds
        assertEquals(10.seconds, reply(until, now = now).wait)
        assertEquals(Duration.ZERO, reply(until, now = now + 60.seconds).wait)
    }
}
