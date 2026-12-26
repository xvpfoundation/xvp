@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.downloads

import com.xvpfoundation.xvp.DownloadStep
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.RequestPurpose
import java.nio.ByteBuffer
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlinx.coroutines.test.runTest

class SinksTest {

    private val list =
        DownloadStep.Load("a", "https://example.com/a.m3u8", range = null, RequestPurpose.Manifest, isFile = false)

    /** Some servers write -1 when they do not know it. */
    @Test
    fun onlyARealLengthCounts() = runTest {
        for ((length, total) in mapOf("7" to 7L, "-1" to null, "many" to null, "99999999999999999999" to null)) {
            val sink = MemorySink(list)
            sink.respond(200, mapOf("Content-Length" to length), uri = null)
            sink.write(ByteBuffer.wrap("#EXTM3U".encodeToByteArray()))
            assertEquals(total, assertIs<End.Read>(sink.end()).total, length)
        }
    }
}
