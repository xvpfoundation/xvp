package com.xvpfoundation.xvp

import android.net.Uri

/** What to send to [address]. The headers of an app only go to the server of its media. */
internal fun Media.headersFor(address: String): Map<String, String> =
    if (Server.of(uri)?.trusts(Server.of(address)) == true) headers else emptyMap()

/** A server as browsers tell them apart. */
internal data class Server(val scheme: String, val host: String, val port: Int) {

    /** Whether [other] may know what is for this one: it is the same, or the same with encryption. */
    fun trusts(other: Server?): Boolean =
        this == other || scheme == "http" && port == PLAIN && other == copy(scheme = "https", port = ENCRYPTED)

    companion object {
        private const val PLAIN = 80
        private const val ENCRYPTED = 443

        /** Null if the address names none. */
        fun of(uri: String): Server? {
            val address = Uri.parse(uri)
            val scheme = address.scheme?.lowercase() ?: return null
            // An address of IPv6 stands in brackets.
            val host = address.host?.lowercase()?.removeSurrounding("[", "]")
            if (host.isNullOrEmpty()) return null
            val port = address.port.takeIf { it >= 0 } ?: if (scheme == "https") ENCRYPTED else PLAIN
            return Server(scheme, host, port)
        }
    }
}
