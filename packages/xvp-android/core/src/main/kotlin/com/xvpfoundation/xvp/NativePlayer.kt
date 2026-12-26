package com.xvpfoundation.xvp

import android.annotation.SuppressLint
import android.os.Process
import android.view.Surface
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicLong
import kotlin.concurrent.thread

/**
 * A player in Rust, with the threads that work for it. Every function can be called on any thread, also after [close].
 *
 * @param roles who works for it. Without [Role.Sound] it opens neither a decoder nor a device for sound
 */
internal class NativePlayer(host: Host, roles: List<Role> = Role.entries) : AutoCloseable {

    /** What a thread does. Rust counts them in this order. */
    enum class Role(val title: String, val priority: Int) {
        /** Reads media, and decides what happens next. */
        Engine("xvp.engine", Process.THREAD_PRIORITY_FOREGROUND),

        /** Shows each picture at its time. */
        @SuppressLint("InlinedApi") // only the name of the number is new
        Pictures("xvp.output", Process.THREAD_PRIORITY_VIDEO),

        /** Never lets the sound run dry. */
        Sound("xvp.sound", Process.THREAD_PRIORITY_AUDIO),
    }

    private val handle = AtomicLong(Native.create(host))

    private val threads = handle.get().let { player ->
        roles.map { role ->
            thread(name = role.title) {
                Process.setThreadPriority(role.priority)
                Native.run(player, role.ordinal)
            }
        }
    }

    init {
        host.player = handle.get()
    }

    fun send(command: Command) {
        val message = command.encode()
        Native.send(handle.get(), message, message.size)
    }

    /** See [Native.received]. */
    fun received(item: Int, id: Int, bytes: ByteBuffer): Boolean {
        val player = handle.get()
        val from = bytes.position()
        val size = bytes.remaining()
        return when {
            bytes.isDirect -> Native.receivedBuffer(player, item, id, bytes, from, size)
            bytes.hasArray() -> Native.received(player, item, id, bytes.array(), bytes.arrayOffset() + from, size)
            // A buffer that nobody may write into hides its array.
            else -> Native.received(player, item, id, ByteArray(size).also(bytes.duplicate()::get), 0, size)
        }
    }

    /** See [Native.offered]. */
    fun offered(item: Int, id: Int, bytes: ByteBuffer): Boolean =
        Native.offered(handle.get(), item, id, bytes, bytes.position(), bytes.remaining())

    /** See [Native.window]. */
    fun show(surface: Surface?): Unit = Native.window(handle.get(), surface)

    /** See [Native.position]. */
    fun position(number: Int): Long = Native.position(handle.get(), number)

    /** See [Native.progress]. */
    fun progress(): LongArray? = Native.progress(handle.get())

    /** See [Native.statistics]. */
    fun statistics(): LongArray? = Native.statistics(handle.get())

    override fun close(): Unit = Native.close(handle.getAndSet(0))

    /** Waits until nothing of it is left after [close]. */
    fun awaitClosed(): Unit = threads.forEach(Thread::join)
}
