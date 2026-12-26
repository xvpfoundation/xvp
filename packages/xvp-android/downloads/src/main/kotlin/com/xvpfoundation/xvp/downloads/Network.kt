package com.xvpfoundation.xvp.downloads

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate

/** Whether there is a network, and whether it costs money. */
internal data class Connection(val isOnline: Boolean, val isMetered: Boolean = false)

/**
 * The network of the app. It says nothing until all is known about a new one, because a download must not take a single
 * byte from a network that costs money.
 */
internal fun Context.network(): Flow<Connection> = callbackFlow {
    val manager = getSystemService(ConnectivityManager::class.java)
    val callback =
        object : ConnectivityManager.NetworkCallback() {
            private var capabilities: NetworkCapabilities? = null
            private var isBlocked = false

            private fun say() {
                val capabilities = capabilities
                val isOnline = capabilities != null && !isBlocked && capabilities.hasInternet
                val _ = trySend(Connection(isOnline, isMetered = capabilities?.costsMoney == true))
            }

            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                this.capabilities = capabilities
                say()
            }

            /** Android can keep an app out, for example to save the battery. */
            override fun onBlockedStatusChanged(network: Network, blocked: Boolean) {
                isBlocked = blocked
                say()
            }

            override fun onLost(network: Network) {
                capabilities = null
                say()
            }
        }
    // Nobody calls while there is no network at all.
    if (manager.activeNetwork == null) {
        val _ = trySend(Connection(isOnline = false))
    }
    try {
        manager.registerDefaultNetworkCallback(callback)
    } catch (error: RuntimeException) {
        // Some devices with Android 11 throw this without a reason, and an app can have a hundred of them at most.
        logWarning("Android does not say how the network is", error)
        val _ = trySend(Connection(isOnline = true, manager.isActiveNetworkMetered))
        return@callbackFlow awaitClose()
    }
    awaitClose { manager.unregisterNetworkCallback(callback) }
}
    .conflate()

/** Not in a hotel that asks for a password first, or at home while the line is down. A job of Android asks the same. */
private val NetworkCapabilities.hasInternet: Boolean
    get() = hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)

private val NetworkCapabilities.costsMoney: Boolean
    get() {
        val isFree = hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
        val isFreeForNow =
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
                hasCapability(NetworkCapabilities.NET_CAPABILITY_TEMPORARILY_NOT_METERED)
        return !isFree && !isFreeForNow
    }
