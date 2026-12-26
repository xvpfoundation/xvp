package com.xvpfoundation.xvp

import android.app.Activity
import android.app.ActivityManager
import android.app.ActivityManager.RunningAppProcessInfo
import android.app.Application
import android.content.ComponentCallbacks2
import android.content.Context
import android.content.res.Configuration
import android.hardware.display.DisplayManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.view.Display
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.CaptioningManager
import java.util.Locale
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.map

// What happens around a player. Each of these registers with Android while somebody collects it, and sends what is true
// at first as well.

/**
 * Where Android tells about sound, the display and the network. The main thread can be busy for a while, and until it had time for
 * headphones that go away, everybody around would hear the film.
 */
internal val deviceHandler: Handler by lazy { Handler(HandlerThread("xvp.device").apply { start() }.looper) }

/** Whether anybody can see the app, in a small window, too. */
internal fun Context.visibility(): Flow<Boolean> {
    val callbacks = callbackFlow {
        val callbacks =
            object : Application.ActivityLifecycleCallbacks {
                override fun onActivityStarted(activity: Activity) {
                    val _ = trySend(true)
                }

                // Another part of the app can have come in its place. Only Android knows that.
                override fun onActivityStopped(activity: Activity) {
                    val _ = trySend(null)
                }

                override fun onActivityCreated(activity: Activity, state: Bundle?) = Unit

                override fun onActivityResumed(activity: Activity) = Unit

                override fun onActivityPaused(activity: Activity) = Unit

                override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit

                override fun onActivityDestroyed(activity: Activity) = Unit
            }
        val application = applicationContext as Application
        application.registerActivityLifecycleCallbacks(callbacks)
        val _ = trySend(null)
        awaitClose { application.unregisterActivityLifecycleCallbacks(callbacks) }
    }
    return callbacks.conflate().map { it ?: isVisible() }
}

private fun isVisible(): Boolean =
    isVisible(RunningAppProcessInfo().also(ActivityManager::getMyMemoryState).importance)

/**
 * What Android says of an app with an activity on the screen, or with only a window of its own. With a foreground service
 * it says something in between, but that can be a download, and Android does not say whether there is a window, too.
 */
internal fun isVisible(importance: Int): Boolean =
    importance == RunningAppProcessInfo.IMPORTANCE_FOREGROUND || importance == RunningAppProcessInfo.IMPORTANCE_VISIBLE

/** Whether there is a network, and whether it costs money. */
internal data class Connection(val isOnline: Boolean = true, val isMetered: Boolean = false)

internal fun Context.connection(): Flow<Connection> =
    // Without the permission nobody knows, and then playback goes on as if all was well.
    if (mayWatchNetwork()) connections().conflate() else emptyFlow()

private fun Context.connections(): Flow<Connection> = callbackFlow {
    val manager = getSystemService(ConnectivityManager::class.java)
    val callback =
        object : ConnectivityManager.NetworkCallback() {
            private var connection = Connection()

            private fun say(next: Connection) {
                connection = next
                val _ = trySend(next)
            }

            override fun onAvailable(network: Network) = say(connection.copy(isOnline = true))

            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) =
                say(connection.copy(isMetered = capabilities.costMoney))

            /** Android can keep an app out, for example to save the battery. */
            override fun onBlockedStatusChanged(network: Network, blocked: Boolean) =
                say(connection.copy(isOnline = !blocked))

            override fun onLost(network: Network) = say(connection.copy(isOnline = false))
        }
    // Nobody calls while there is no network at all.
    if (manager.activeNetwork == null) {
        val _ = trySend(Connection(isOnline = false))
    }
    try {
        // Without a handler, Android starts a thread only for this.
        manager.registerDefaultNetworkCallback(callback, deviceHandler)
    } catch (error: RuntimeException) {
        // Some devices with Android 11 throw this without a reason, and an app can have a hundred of them at most.
        logWarning("Android does not say how the network is", error)
        return@callbackFlow awaitClose()
    }
    awaitClose { manager.unregisterNetworkCallback(callback) }
}

private val NetworkCapabilities.costMoney: Boolean
    get() {
        val isFree = hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
        val isFreeForNow =
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
                hasCapability(NetworkCapabilities.NET_CAPABILITY_TEMPORARILY_NOT_METERED)
        return !isFree && !isFreeForNow
    }

/** Says when Android needs memory, or does not show the app any more. */
internal fun Context.shortages(): Flow<Unit> = callbackFlow {
    val callbacks =
        object : ComponentCallbacks2 {
            override fun onTrimMemory(level: Int) {
                val _ = trySend(Unit)
            }

            override fun onConfigurationChanged(configuration: Configuration) = Unit

            @Deprecated("Android calls onTrimMemory as well")
            override fun onLowMemory() = Unit
        }
    val application = applicationContext
    application.registerComponentCallbacks(callbacks)
    awaitClose { application.unregisterComponentCallbacks(callbacks) }
}

/** What the device and its viewer want, but for the network. */
internal fun Context.surroundings(): Flow<Surroundings> {
    val changes = callbackFlow {
        val change = { val _ = trySend(Unit) }
        val callbacks =
            object : ComponentCallbacks2 {
                override fun onConfigurationChanged(configuration: Configuration) = change()

                override fun onTrimMemory(level: Int) = Unit

                @Deprecated("Android calls onTrimMemory as well")
                override fun onLowMemory() = Unit
            }
        val listener =
            object : CaptioningManager.CaptioningChangeListener() {
                override fun onEnabledChanged(enabled: Boolean) = change()

                override fun onLocaleChanged(locale: Locale?) = change()
            }
        val captions = getSystemService(CaptioningManager::class.java)
        val application = applicationContext
        application.registerComponentCallbacks(callbacks)
        captions.addCaptioningChangeListener(listener)
        change()
        awaitClose {
            captions.removeCaptioningChangeListener(listener)
            application.unregisterComponentCallbacks(callbacks)
        }
    }
    return changes.conflate().map { readSurroundings() }
}

/** What the viewer speaks, the best one first. */
internal val Context.languages: List<String>
    get() {
        val locales = applicationContext.resources.configuration.locales
        return List(locales.size()) { locales[it].toLanguageTag() }
    }

internal fun Context.readSurroundings(): Surroundings {
    val displays = getSystemService(DisplayManager::class.java)
    val display = displays.getDisplay(Display.DEFAULT_DISPLAY)
    val captions = getSystemService(CaptioningManager::class.java)
    val accessibility = getSystemService(AccessibilityManager::class.java)
    return Surroundings(
        languages = languages,
        showsHdr = display?.isHdr == true,
        wantsCaptions = captions.isEnabled,
        captionLanguage = captions.locale?.toLanguageTag(),
        wantsDescription =
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && accessibility.isAudioDescriptionRequested,
        matchesFrameRate =
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                displays.matchContentFrameRateUserPreference == DisplayManager.MATCH_CONTENT_FRAMERATE_ALWAYS,
    )
}

internal val Context.isTelevision: Boolean
    get() {
        val mode = resources.configuration.uiMode and Configuration.UI_MODE_TYPE_MASK
        return mode == Configuration.UI_MODE_TYPE_TELEVISION
    }
