package com.xvpfoundation.xvp

import android.os.Build
import android.os.StrictMode
import android.os.strictmode.Violation
import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.ConcurrentLinkedQueue
import kotlin.test.assertTrue
import org.junit.rules.ExternalResource

/**
 * Fails a test if something was not closed, if hidden parts of Android were used, or if the main thread had to wait for
 * the disk or the network.
 */
class StrictRule : ExternalResource() {
    private val found = ConcurrentLinkedQueue<Violation>()
    private val earlier = StrictMode.getVmPolicy()
    private var earlierOnMain = StrictMode.ThreadPolicy.LAX

    override fun before() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) return // nobody could tell us
        val policy =
            StrictMode.VmPolicy.Builder()
                .detectLeakedClosableObjects()
                .detectLeakedRegistrationObjects()
                .detectNonSdkApiUsage()
                .detectUntaggedSockets()
                .penaltyListener(Runnable::run) { if (it.isOurs) found += it }
                .build()
        StrictMode.setVmPolicy(policy)
        val onMain =
            StrictMode.ThreadPolicy.Builder()
                .detectAll()
                // Android itself reads files there when a screen opens.
                .penaltyListener(Runnable::run) { if (it.isOurs && it.comesFromUs) found += it }
                .build()
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            earlierOnMain = StrictMode.getThreadPolicy()
            StrictMode.setThreadPolicy(onMain)
        }
    }

    override fun after() {
        // Android notices what nobody has closed when the memory is taken back.
        Runtime.getRuntime().gc()
        Runtime.getRuntime().runFinalization()
        StrictMode.setVmPolicy(earlier)
        InstrumentationRegistry.getInstrumentation().runOnMainSync { StrictMode.setThreadPolicy(earlierOnMain) }
        assertTrue(found.isEmpty(), found.joinToString("\n") { it.stackTraceToString() })
    }

    private val Violation.isOurs: Boolean
        get() = stackTrace.none { frame -> OTHERS.any(frame.className::startsWith) }

    private val Violation.comesFromUs: Boolean
        get() = stackTrace.any { it.className.startsWith("com.xvpfoundation.xvp.") }

    private companion object {
        /** The web server and the search for leaks have faults of their own. */
        val OTHERS = listOf("mockwebserver3", "okhttp3", "leakcanary", "curtains")
    }
}
