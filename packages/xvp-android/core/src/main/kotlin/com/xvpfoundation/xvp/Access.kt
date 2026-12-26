package com.xvpfoundation.xvp

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.InetAddresses
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.security.NetworkSecurityPolicy
import androidx.annotation.ChecksSdkIntAtLeast
import androidx.annotation.RequiresApi
import java.io.IOException
import java.net.InetAddress
import java.net.NetworkInterface
import java.net.SocketException
import java.net.UnknownHostException

/** Whether Android lets the app talk to a [server]. All of this can wait for a name server. */
internal class Access(private val context: Context?, private val server: Server) {

    /** Throws if it does not. Otherwise a viewer would wait for an answer that cannot come. */
    fun check() {
        if (server.scheme == "http" && !NetworkSecurityPolicy.getInstance().isCleartextTrafficPermitted(server.host)) {
            throw XvpException.Blocked(AccessProblem.ClearText)
        }
        if (context == null || !needsPermission(context)) return
        val isClear = InetAddresses.isNumericAddress(server.host) || server.host.endsWith(".local")
        if (isClear && addresses().any { it.isBeside(context) }) {
            throw XvpException.Blocked(AccessProblem.LocalNetwork)
        }
    }

    /** What to say instead of [error]. Android lets a request into the home network run into nothing. */
    fun explain(error: IOException): Exception {
        if (error is UnknownHostException || context == null || !needsPermission(context)) return error
        // Without a network, that is what is wrong.
        if (context.network == null) return error
        val isLocal = addresses().any { it.isPrivate() || it.isBeside(context) }
        return if (isLocal) XvpException.Blocked(AccessProblem.LocalNetwork, error) else error
    }

    /** Where the server is, if that is not this device, which nobody has to allow. */
    private fun addresses(): List<InetAddress> =
        try {
            InetAddress.getAllByName(server.host).filterNot { it.isThisDevice() }
        } catch (_: UnknownHostException) {
            emptyList()
        }
}

private fun InetAddress.isThisDevice(): Boolean =
    try {
        isLoopbackAddress || NetworkInterface.getByInetAddress(this) != null
    } catch (_: SocketException) {
        false // Android does not say it
    }

/** Whether Android 17 keeps this app out of the network at home until the viewer allows it. */
@ChecksSdkIntAtLeast(api = Build.VERSION_CODES.CINNAMON_BUN)
private fun needsPermission(context: Context): Boolean =
    Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN &&
        context.applicationInfo.targetSdkVersion >= Build.VERSION_CODES.CINNAMON_BUN &&
        context.checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) != PackageManager.PERMISSION_GRANTED

/** The network that apps use. Null if there is none, and if the app may not know. */
private val Context.network: Network?
    get() = if (mayWatchNetwork()) getSystemService(ConnectivityManager::class.java).activeNetwork else null

/** The addresses that Android means by the network at home. */
private fun InetAddress.isPrivate(): Boolean {
    val (first, second) = address.map { it.toInt() and 0xff }
    val isBehindProvider = address.size == 4 && first == 100 && second in 64..127
    return isSiteLocalAddress || isLinkLocalAddress || isMulticastAddress || isBehindProvider
}

/** Whether this device talks to it without a router in between, over a network that others share. */
@RequiresApi(Build.VERSION_CODES.CINNAMON_BUN)
private fun InetAddress.isBeside(context: Context): Boolean {
    val network = context.network ?: return false
    val manager = context.getSystemService(ConnectivityManager::class.java)
    val capabilities = manager.getNetworkCapabilities(network) ?: return false
    val isShared =
        capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ||
            capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
    if (!isShared || capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) return false
    val routes = manager.getLinkProperties(network)?.routes.orEmpty()
    return isMulticastAddress || routes.any { !it.hasGateway() && it.matches(this) }
}
