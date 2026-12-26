package com.xvpfoundation.xvp

import android.content.Context
import android.content.ContextWrapper
import android.content.pm.PackageManager
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertNotEquals
import kotlin.test.assertSame
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class SystemLoaderTest {

    private val app = RuntimeEnvironment.getApplication()

    @AfterTest fun tidy(): Unit = SystemLoader.start(app)

    /** An app that hears the first question of whoever makes the stack. */
    private fun app(onStack: () -> Unit) =
        object : ContextWrapper(app) {
            override fun getApplicationContext(): Context = this

            override fun checkSelfPermission(permission: String): Int {
                onStack()
                return PackageManager.PERMISSION_DENIED
            }
        }

    @Test
    fun nobodyWaitsForAWarmUp() {
        val worker = CompletableFuture<Thread>()
        val context = app {
            val _ = worker.complete(Thread.currentThread())
        }
        Xvp.warmUp(context, SystemLoader(remembers = false))
        assertNotEquals(Thread.currentThread(), worker.get(10, TimeUnit.SECONDS))
    }

    @Test
    fun aWarmUpThatFailsDoesNotEndTheApp() {
        val mistake = IllegalStateException("No network on this device")
        val caught = CompletableFuture<Throwable>()
        withLogger({ _, _, cause -> if (cause == mistake) caught.complete(cause) }) {
            Xvp.warmUp(app { throw mistake }, SystemLoader(remembers = false))
            assertSame(mistake, caught.get(10, TimeUnit.SECONDS))
        }
    }
}
