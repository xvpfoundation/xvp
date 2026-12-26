@file:OptIn(ExperimentalCoroutinesApi::class)

package com.xvpfoundation.xvp.downloads

import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowNetwork
import org.robolectric.shadows.ShadowNetworkCapabilities

@RunWith(RobolectricTestRunner::class)
class NetworkTest {

    private fun capabilities(vararg all: Int): NetworkCapabilities =
        ShadowNetworkCapabilities.newInstance().also { all.forEach(shadowOf(it)::addCapability) }

    /** At home the Wi-Fi stays when the line is down. The download has to wait then, and not fail. */
    @Test
    fun aNetworkWithoutTheInternetIsNone() = runTest(UnconfinedTestDispatcher()) {
        val context = RuntimeEnvironment.getApplication()
        var last: Connection? = null
        context.network().onEach { last = it }.launchIn(backgroundScope)
        val manager = context.getSystemService(ConnectivityManager::class.java)
        val callback = shadowOf(manager).networkCallbacks.single()
        val network = ShadowNetwork.newInstance(1)

        callback.onCapabilitiesChanged(network, capabilities(NetworkCapabilities.NET_CAPABILITY_NOT_METERED))
        assertEquals(Connection(isOnline = false), last)
        callback.onCapabilitiesChanged(
            network,
            capabilities(NetworkCapabilities.NET_CAPABILITY_VALIDATED, NetworkCapabilities.NET_CAPABILITY_NOT_METERED),
        )
        assertEquals(Connection(isOnline = true), last)
        callback.onCapabilitiesChanged(network, capabilities(NetworkCapabilities.NET_CAPABILITY_VALIDATED))
        assertEquals(Connection(isOnline = true, isMetered = true), last)
        callback.onLost(network)
        assertEquals(Connection(isOnline = false), last)
    }
}
