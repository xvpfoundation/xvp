package com.xvpfoundation.xvp

import android.content.Context
import android.content.ContextWrapper
import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.runner.RunWith

/** What the stack of newer devices remembers of servers. [WebLoaderTest] has everything else. */
@RunWith(AndroidJUnit4::class)
class HttpEngineStackTest {

    @get:Rule val strict = StrictRule()

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val memory = File(context.cacheDir, "servers")
    private val server = MockWebServer()

    @BeforeTest
    fun open() {
        assumeTrue(Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
        val _ = memory.deleteRecursively()
        server.serveEncrypted()
        server.start()
    }

    @AfterTest
    fun close() {
        server.close()
        val _ = memory.deleteRecursively()
    }

    private fun load(stack: HttpStack): String = runBlocking {
        server.enqueue(MockResponse(body = "film"))
        WebLoader(context, stack).take(MediaRequest(server.url("/secret.mp4").toString())).text
    }

    @Test
    fun aServerIsRememberedAndTheFilmIsNot() {
        val stack = HttpEngineStack(context, memory)
        assertEquals("film", load(stack))
        stack.close()
        val texts = memory.walk().filter { it.isFile }.map { it.readBytes().decodeToString() }.toList()
        assertTrue(texts.any { "https://localhost:${server.port}" in it }, "nothing in ${memory.walk().toList()}")
        assertTrue(texts.none { "secret" in it })
    }

    @Test
    fun aPrivateLoaderLeavesNothingOnTheDevice() {
        val app =
            object : ContextWrapper(context) {
                override fun getApplicationContext(): Context = this

                override fun getCacheDir(): File = memory
            }
        SystemLoader.start(app)
        try {
            for (remembers in listOf(false, true)) {
                server.enqueue(MockResponse(body = "film"))
                val request = MediaRequest(server.url("/secret.mp4").toString())
                assertEquals("film", runBlocking { SystemLoader(remembers).take(request) }.text)
                assertEquals(remembers, memory.exists(), "${memory.walk().toList()}")
            }
        } finally {
            SystemLoader.start(context)
        }
    }

    @Test
    fun whoeverFindsTheMemoryTakenWorksWithoutIt() {
        val stacks = List(2) { HttpEngineStack(context, memory) }
        stacks.forEach { assertEquals("film", load(it)) }
        stacks.forEach { it.close() }
    }
}
