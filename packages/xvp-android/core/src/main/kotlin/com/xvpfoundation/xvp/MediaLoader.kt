@file:JvmName("MediaLoaderKt")

package com.xvpfoundation.xvp

import java.io.IOException
import java.nio.ByteBuffer

/**
 * Where bytes come from. All that a player or an inspector asks for passes it: playlists, media, keys, subtitles and
 * pictures. Only files, `content` and `data` addresses and assets do not.
 *
 * Most apps change [System] with [preparing] or [withBytes]. Write your own to use the HTTP client of the app.
 */
public fun interface MediaLoader {

    /**
     * Answers [request]: calls [MediaSink.respond] once, then [MediaSink.write] for each piece, then returns. It runs on
     * a background dispatcher, may block, and is cancelled when nobody needs the answer any more. An [IOException] is a
     * lost connection, and the player tries again. Any other exception is a refusal, and it does not.
     */
    public suspend fun load(request: MediaRequest, sink: MediaSink)

    public companion object {

        /**
         * The HTTP stack of Android: `HttpEngine` where the device has it, `HttpURLConnection` elsewhere. The proxy, the
         * certificates and the private DNS of the device count, and the network security configuration of the app.
         *
         * `HttpEngine` keeps the names of servers in the cache folder of the app, and what they can do, so that the next
         * start connects sooner. It keeps no media and no address of a film. [Private] keeps nothing.
         */
        public val System: MediaLoader
            get() = SystemLoader.Usual

        /** The same as [System], but no name of a server stays on the device. For a private mode, for example. */
        public val Private: MediaLoader
            get() = SystemLoader.Private
    }
}

/** Takes the answer of a [MediaLoader]. XVP makes it. */
@SubclassOptInRequired(InternalXvpApi::class)
public interface MediaSink {

    /**
     * What the server says before the first byte.
     *
     * @param status the status of HTTP. For a part of a file from elsewhere say 206
     * @param uri where the answer comes from in the end. Null if nobody sent the request elsewhere
     */
    public suspend fun respond(status: Int, headers: Map<String, String> = emptyMap(), uri: String? = null)

    /**
     * Takes the bytes from the position of the buffer up to its limit. Waits while the player has enough. The buffer is
     * yours again when this returns.
     */
    public suspend fun write(bytes: ByteBuffer)
}

/**
 * Lets [prepare] change every request before it goes out: add a token, sign the address, or throw to refuse it.
 *
 * After 401 or 403 it is asked once more with [MediaRequest.wasRefused], so that it can get a new token. If several
 * requests are refused at the same time, one call gets it and the others use what it brought. [MediaLoader.System] asks
 * again for each redirect to another server.
 *
 * It sees requests to all servers that a playlist names. Look at the address before you add a secret. Several calls can
 * run at the same time.
 */
public fun MediaLoader.preparing(prepare: suspend (MediaRequest) -> MediaRequest): MediaLoader =
    PreparingLoader(this, prepare)

/**
 * Takes addresses that begin with `scheme:` from the app: bytes in memory, a locked file, a database. [open] is called
 * for each item that needs it, and what it returns is closed when nobody reads it any more.
 */
public fun MediaLoader.withBytes(scheme: String, open: suspend (uri: String) -> ByteSource): MediaLoader {
    require(scheme.isNotEmpty() && scheme.all { it.isLetterOrDigit() || it in "+-." }) { "Leave out what follows it" }
    return BytesLoader(this, scheme, open)
}

/** Bytes that an app holds. Calls come one after the other, from a background thread. */
public interface ByteSource : AutoCloseable {

    /** How many there are. Null if nobody knows, and then there is no seeking. */
    public val size: Long?

    /** Puts bytes from [position] on into [into] and says how many, or -1 at the end. Waits until there is at least one. */
    public suspend fun read(position: Long, into: ByteBuffer): Int
}

/** Bytes in memory. */
public fun ByteSource(bytes: ByteArray): ByteSource =
    object : ByteSource {
        override val size = bytes.size.toLong()

        override suspend fun read(position: Long, into: ByteBuffer): Int {
            if (position >= size) return -1
            val count = minOf(into.remaining().toLong(), size - position).toInt()
            into.put(bytes, position.toInt(), count)
            return count
        }

        override fun close() = Unit
    }
