package com.xvpfoundation.xvp

import android.net.TrafficStats
import java.io.IOException
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

/** A server that says to each request what a test wants, also what no web server would say. */
internal class RawServer(private val answer: Call.() -> Unit) : AutoCloseable {

    /** One request. Its connection ends when the answer does. */
    class Call(
        /** 1 for the first one. */
        val number: Int,
        private val head: List<String>,
        private val socket: Socket,
    ) {
        val out: OutputStream = socket.getOutputStream()

        val path: String = head.first().split(' ')[1]

        /** Whether it wants only what comes before the bytes. */
        val isHead: Boolean = head.first().startsWith("HEAD ")

        /** The first byte that it wants. Null if it wants all of them. */
        val from: Int?
            get() = range?.substringBefore('-')?.toInt()

        /** The last byte that it wants. */
        val to: Int?
            get() = range?.substringAfter('-')?.toIntOrNull()

        private val range: String?
            get() = head.find { it.startsWith("Range:", ignoreCase = true) }?.substringAfter("bytes=")

        /** The beginning of an answer, with the empty line behind it. */
        fun begin(status: String, vararg headers: String) =
            say((listOf("HTTP/1.1 $status", "Connection: close") + headers).joinToString("\r\n", postfix = "\r\n\r\n"))

        fun say(text: String) = say(text.encodeToByteArray())

        fun say(bytes: ByteArray, from: Int = 0, to: Int = bytes.size) {
            out.write(bytes, from, to - from)
            out.flush()
        }

        /** Breaks the connection, as a router does that has forgotten it. */
        fun reset() {
            socket.setSoLinger(true, 0)
            socket.close()
        }
    }

    private val server = tagged { ServerSocket(0, 50, InetAddress.getByAddress(ByteArray(4))) }
    private val threads = Executors.newCachedThreadPool()
    private val sockets = ConcurrentHashMap.newKeySet<Socket>()
    private val calls = AtomicInteger()

    /** How often anybody has asked. */
    val count: Int
        get() = calls.get()

    init {
        threads.execute {
            try {
                while (true) {
                    val socket = tagged(server::accept)
                    sockets += socket
                    threads.execute { serve(socket) }
                }
            } catch (_: IOException) {
                // It is closed.
            }
        }
    }

    /** `StrictMode` wants to know whose sockets these are. */
    private fun <T> tagged(open: () -> T): T {
        TrafficStats.setThreadStatsTag(1)
        try {
            return open()
        } finally {
            TrafficStats.clearThreadStatsTag()
        }
    }

    fun at(path: String): String = "http://localhost:${server.localPort}/$path"

    private fun serve(socket: Socket) {
        try {
            socket.use {
                val lines = it.getInputStream().bufferedReader(Charsets.ISO_8859_1)
                val head = generateSequence(lines::readLine).takeWhile(String::isNotEmpty).toList()
                if (head.isNotEmpty()) Call(calls.incrementAndGet(), head, it).answer()
            }
        } catch (_: IOException) {
            // Nobody listens any more.
        } catch (_: InterruptedException) {
            // The test is over.
        } finally {
            sockets -= socket
        }
    }

    override fun close() {
        server.close()
        sockets.forEach(Socket::close)
        val _ = threads.shutdownNow()
    }
}
