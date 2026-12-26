package com.xvpfoundation.xvp

import android.Manifest
import android.annotation.SuppressLint
import android.app.Application
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.ext.SdkExtensions
import androidx.annotation.ChecksSdkIntAtLeast
import java.io.File
import kotlinx.coroutines.asExecutor

/**
 * See [MediaLoader.System] and [MediaLoader.Private]. There is one of each for the whole process, because its connections
 * serve all players.
 *
 * @param remembers whether it keeps on this device what it knows of servers
 */
internal class SystemLoader(private val remembers: Boolean) : MediaLoader {

    private val best by lazy {
        val context = checkNotNull(appContext)
        val stack =
            if (context.mayUseHttpEngine()) HttpEngineStack(context, if (remembers) context.memoryOfServers() else null)
            else UrlConnectionStack
        WebLoader(context, stack)
    }

    /** Makes the stack on another thread, so that no byte has to wait for it. */
    fun getReady() {
        if (appContext == null) return
        WebLoader.DISPATCHER.asExecutor().execute {
            try {
                val _ = best
            } catch (error: RuntimeException) {
                // The next request tries it again, and its item can fail. Here it would end the app.
                logWarning("The network is not ready", error)
            }
        }
    }

    /** `HttpEngine` needs a context. Whoever loads before the first player or inspector is there gets the old stack. */
    override suspend fun load(request: MediaRequest, sink: MediaSink) {
        val loader = if (appContext == null) WebLoader(context = null, UrlConnectionStack) else best
        loader.load(request, sink)
    }

    companion object {
        val Usual = SystemLoader(remembers = true)
        val Private = SystemLoader(remembers = false)

        @Volatile private var appContext: Context? = null

        /** Costs nothing. The stack itself comes with [getReady] or with the first request. */
        fun start(context: Context) {
            appContext = context.applicationContext
        }
    }
}

/** The loader of ours that all others are built on. Null if that one comes from the app. */
internal val MediaLoader.system: SystemLoader?
    get() =
        when (this) {
            is SystemLoader -> this
            is PreparingLoader -> loader.system
            is BytesLoader -> loader.system
            else -> null
        }

/** Whether this Android has `HttpEngine`, and the app can use it. */
@ChecksSdkIntAtLeast(api = 7, extension = Build.VERSION_CODES.S)
internal fun Context.mayUseHttpEngine(): Boolean =
    (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE ||
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
            SdkExtensions.getExtensionVersion(Build.VERSION_CODES.S) >= 7) &&
        // Without this permission `HttpEngine` ends the whole app, on a thread of its own.
        mayWatchNetwork()

/** Two processes must not share this. */
@SuppressLint("NewApi") // whoever has `HttpEngine` has this for long
private fun Context.memoryOfServers(): File = File(cacheDir, "xvp-network/${Application.getProcessName()}")

/** Our manifest asks for this, but an app can take it out again. */
internal fun Context.mayWatchNetwork(): Boolean =
    checkSelfPermission(Manifest.permission.ACCESS_NETWORK_STATE) == PackageManager.PERMISSION_GRANTED
