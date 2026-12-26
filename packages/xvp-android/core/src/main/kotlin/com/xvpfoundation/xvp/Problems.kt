package com.xvpfoundation.xvp

import java.io.IOException
import java.net.SocketTimeoutException
import java.time.DateTimeException
import java.time.Instant
import java.time.format.DateTimeFormatter
import kotlin.time.Clock
import kotlin.time.Duration
import kotlin.time.Duration.Companion.days
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

/**
 * What the loads of one item have run into. Rust decides whether that is the end, but knows only numbers. An app wants to
 * see the exception itself. All loads write here, so everything has a lock.
 */
internal class Trouble(
    /** Whether the media is on this device. */
    private val isLocal: Boolean
) {
    private var refusal: XvpException? = null
    private var loss: IOException? = null
    private var output: XvpException? = null
    private val purposes = HashMap<Int, RequestPurpose>()

    /** Nobody can load this, and it is of no use to try again. */
    @Synchronized
    fun refused(error: XvpException) {
        refusal = error
    }

    /** A connection is gone. */
    @Synchronized
    fun lost(error: IOException) {
        loss = error
    }

    /** A [MediaLoader] has thrown this. The answer is what Rust hears of it. */
    @Synchronized
    fun thrown(error: Exception): Command.Cause =
        if (error is IOException) {
            lost(error)
            if (error is SocketTimeoutException) Command.Cause.Timeout else Command.Cause.Lost
        } else {
            refused(error as? XvpException ?: XvpException.Blocked(AccessProblem.RefusedByApp, error))
            Command.Cause.Refused
        }

    /** A server has answered with an error. */
    @Synchronized
    fun answered(status: Int, purpose: RequestPurpose) {
        purposes[status] = purpose
    }

    /** A decoder or a sound device gave up. */
    @Synchronized
    fun broken(error: XvpException.Output) {
        output = error
    }

    @Synchronized
    fun explain(problem: Problem): XvpException =
        when (problem.kind) {
            Problem.Kind.Network -> XvpException.Network(cause = loss)
            Problem.Kind.Timeout -> XvpException.Network(isTimeout = true, cause = loss)
            Problem.Kind.Http ->
                XvpException.Http(problem.status, purposes[problem.status] ?: RequestPurpose.Media, problem.wait)
            Problem.Kind.Refused ->
                refusal ?: if (isLocal) XvpException.Storage() else XvpException.Network(cause = loss)
            Problem.Kind.Decoder,
            Problem.Kind.Quality,
            Problem.Kind.Feature -> XvpException.Unsupported(problem.details, problem.needsFfmpeg)
            Problem.Kind.Media -> output ?: XvpException.Damaged(problem.details.joinToString())
            Problem.Kind.Other -> XvpException.Internal(problem.details.joinToString())
        }
}

/**
 * An answer with this header comes from this device, whatever its address says. So its speed says nothing about the
 * network.
 */
@InternalXvpApi public const val NEARBY: String = "xvp-nearby"

/** What Rust wants to know about the answer of a server that came from [address]. The time [now] counts from 1970. */
@OptIn(InternalXvpApi::class)
internal fun reply(
    status: Int,
    headers: Map<String, String>,
    address: String,
    now: Duration = Clock.System.now().toEpochMilliseconds().milliseconds,
): Reply {
    val all = headers.mapKeys { (name, _) -> name.lowercase() }
    val date = all["date"]
    return Reply(
        status = status,
        length = all["content-length"]?.toLongOrNull()?.takeIf { it >= 0 },
        range = all["content-range"],
        version = all["etag"],
        date = date,
        wait = all["retry-after"]?.let { delay(it, since = date?.let(::dateOf) ?: now) },
        address = address,
        station = all["icy-name"],
        interval = all["icy-metaint"]?.trim()?.toIntOrNull()?.takeIf { it > 0 },
        isNearby = NEARBY in all,
    )
}

/** Reads a `Retry-After`: so many seconds, or a date. */
private fun delay(text: String, since: Duration): Duration? {
    val delay = text.trim().toLongOrNull()?.seconds ?: dateOf(text)?.minus(since)
    // Nobody waits longer than this for a film, and a number can be anything.
    return delay?.coerceIn(Duration.ZERO, 1.days)
}

/** Reads a date such as "Thu, 24 Dec 2026 19:00:00 GMT", and counts from 1970. */
private fun dateOf(text: String): Duration? =
    try {
        Instant.from(DateTimeFormatter.RFC_1123_DATE_TIME.parse(text.trim())).epochSecond.seconds
    } catch (_: DateTimeException) {
        null
    }
