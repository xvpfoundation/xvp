package com.xvpfoundation.xvp

import android.content.Context
import android.net.Uri
import android.util.Base64
import java.io.IOException
import java.net.ProtocolException
import java.nio.ByteBuffer
import java.util.TreeMap
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** Sends one request, and follows nobody. */
internal interface HttpStack {
    /**
     * Passes the answer on to [sink], unless the server wants the request to go elsewhere.
     *
     * @param from where the answer comes from, if that is not where the first request went
     */
    suspend fun send(request: MediaRequest, sink: MediaSink, from: String?): Redirect?
}

/** Can take bytes on the thread of the network, which saves two turns through other threads. */
@OptIn(InternalXvpApi::class)
internal interface EagerSink : MediaSink {
    /**
     * Takes the bytes of a direct buffer, without a wait. False if the player has enough for now, and then they have to
     * go to [write].
     */
    fun offer(bytes: ByteBuffer): Boolean
}

/** The server knows another place. */
internal class Redirect(val status: Int, val uri: String) {
    companion object {
        val STATUS: Set<Int> = setOf(301, 302, 303, 307, 308)
    }
}

/** Loads from web servers, and does all that is the same for both stacks. */
internal class WebLoader(private val context: Context?, private val stack: HttpStack) : MediaLoader {

    override suspend fun load(request: MediaRequest, sink: MediaSink): Unit =
        withContext(DISPATCHER) {
            var next = request
            repeat(MOST_REDIRECTS + 1) {
                val redirect = send(next, sink, from = next.uri.takeIf { it != request.uri }) ?: return@withContext
                next = next.follow(redirect)
            }
            throw XvpException.Network(cause = ProtocolException("Too many redirects"))
        }

    private suspend fun send(request: MediaRequest, sink: MediaSink, from: String?): Redirect? {
        val server = Server.of(request.uri)?.takeIf { it.scheme in SCHEMES }
        server ?: throw XvpException.Network(cause = ProtocolException("The address begins with neither http nor https"))
        val access = Access(context, server)
        access.check()
        return try {
            stack.send(request.withLogin(), sink, from)
        } catch (error: IOException) {
            // A request also ends this way when nobody wants it any more.
            currentCoroutineContext().ensureActive()
            throw access.explain(error)
        }
    }

    /** The same request for another place. Another server gets to know nothing that was for the first one. */
    private suspend fun MediaRequest.follow(redirect: Redirect): MediaRequest {
        // All but 307 and 308 turn a POST into a GET.
        val next = copy(uri = redirect.uri, body = body.takeIf { redirect.status > 303 })
        val first = Server.of(uri)
        val second = Server.of(redirect.uri)
        // Whoever listens learns the address, which can hold a secret.
        if (first?.scheme == "https" && second?.scheme == "http") {
            throw XvpException.Blocked(AccessProblem.ClearText)
        }
        if (first?.trusts(second) == true) return next
        // These say how playback goes, and the delivery network behind the first server wants to know that.
        // And a radio station is asked for the names of its songs.
        val public = next.copy(headers = headers.filterKeys(::isForEveryServer))
        return currentCoroutineContext()[Redirects]?.prepare(public) ?: public
    }

    private fun isForEveryServer(header: String): Boolean =
        header.startsWith("CMCD-", ignoreCase = true) || header.equals("Icy-MetaData", ignoreCase = true)

    /** A camera or a server at home often has its name and password in the address. */
    private fun MediaRequest.withLogin(): MediaRequest {
        val address = Uri.parse(uri)
        val login = address.userInfo ?: return this
        val token = Base64.encodeToString(login.encodeToByteArray(), Base64.NO_WRAP)
        val rest = address.buildUpon().encodedAuthority(address.encodedAuthority?.substringAfterLast('@')).build()
        return copy(uri = rest.toString(), headers = mapOf("Authorization" to "Basic $token") + headers)
    }

    companion object {
        val SCHEMES: Set<String> = setOf("http", "https")

        /** Where loads run. An app that keeps all threads of [Dispatchers.IO] busy does not stop a film this way. */
        val DISPATCHER: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(64, "xvp.loads")

        /** As browsers do. */
        private const val MOST_REDIRECTS = 20
    }
}

/** What to say to a server. */
internal fun MediaRequest.allHeaders(): Map<String, String> {
    val all = TreeMap<String, String>(String.CASE_INSENSITIVE_ORDER)
    all += headers
    all -= setOf("Range", "Accept-Encoding")
    range?.let { all["Range"] = "bytes=${it.first}-" + if (it.last == Long.MAX_VALUE) "" else it.last }
    // What is compressed has neither the length nor the parts that Rust counts on. A text may get smaller on its way.
    val isRaw = range != null || isHeadOnly || purpose == RequestPurpose.Media || purpose == RequestPurpose.Thumbnail
    if (isRaw) all["Accept-Encoding"] = "identity"
    if (skipsCache) all["Cache-Control"] = "no-cache"
    if (body != null && "Content-Type" !in all) all["Content-Type"] = "application/octet-stream"
    return all
}

/** After such a silence a connection is dead, even if the request can wait. */
internal val MediaRequest.patience: Duration
    get() = timeout ?: 60.seconds

/** So that an app can tell our connections from its own ones, and `StrictMode` has nothing to say. */
internal const val TRAFFIC_TAG: Int = 0x585650
