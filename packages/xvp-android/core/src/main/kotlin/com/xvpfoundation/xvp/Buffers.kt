package com.xvpfoundation.xvp

import java.nio.Buffer
import java.nio.ByteBuffer
import java.util.concurrent.ArrayBlockingQueue

/** Direct buffers for bytes on their way to Rust. To make one costs more than to fill it. */
internal object Buffers {
    const val SIZE = 64 shl 10

    /** Enough for the pictures and the sound of a film, and for what comes beside them. */
    private val free = ArrayBlockingQueue<ByteBuffer>(4)

    fun take(): ByteBuffer = free.poll() ?: ByteBuffer.allocateDirect(SIZE)

    fun give(buffer: ByteBuffer) {
        val _ = free.offer(buffer)
    }
}

/**
 * Shows only the bytes from one place up to another. A [ByteBuffer] has functions of its own for this, but not on an old
 * Android, so this takes those of a [Buffer].
 */
internal fun Buffer.window(from: Int, until: Int) {
    clear()
    position(from)
    limit(until)
}

/** Leaves nothing to read, as if somebody had taken all of it. */
internal fun Buffer.skip() {
    position(limit())
}
