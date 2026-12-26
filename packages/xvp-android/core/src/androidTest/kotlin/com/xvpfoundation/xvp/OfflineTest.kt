package com.xvpfoundation.xvp

import android.net.ConnectivityManager
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.net.Inet4Address
import java.util.concurrent.CountDownLatch
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.measureTime
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import mockwebserver3.MockResponse
import mockwebserver3.SocketEffect
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** The network of the whole device goes away, and comes back. */
@RunWith(AndroidJUnit4::class)
class OfflineTest {

    /** Without a screen of the app nobody would see it, and nothing would play. */
    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(StageRule())

    private val connectivity =
        InstrumentationRegistry.getInstrumentation().targetContext.getSystemService(ConnectivityManager::class.java)
    private val server = MediaServer()
    private val sender = Sender()
    private val player = TestPlayer()

    @AfterTest
    fun close(): Unit = runBlocking {
        setOnline(true)
        player.close()
        player.engine.awaitClosed()
        server.close()
        sender.close()
    }

    /** The addresses of this device in the network that apps use. */
    private val addresses: List<String>
        get() {
            val properties = connectivity.getLinkProperties(connectivity.activeNetwork)
            val all = properties?.linkAddresses.orEmpty().map { it.address }
            return all.filterIsInstance<Inet4Address>().mapNotNull { it.hostAddress }
        }

    /** One of them. It is gone without a network, which is not so for "localhost". */
    private val host = addresses.first()

    private suspend fun setOnline(isOnline: Boolean) {
        val word = if (isOnline) "enable" else "disable"
        val time = measureTime {
            // Never the other way around, or the device is online with an address that has no server.
            (if (isOnline) listOf("wifi", "data") else listOf("data", "wifi")).forEach { rootShell("svc $it $word") }
            withTimeout(40.seconds) {
                while (if (isOnline) host !in addresses else connectivity.activeNetwork != null) delay(50.milliseconds)
            }
        }
        Log.i("XVPTest", "The network is ${word}d after $time")
    }

    @Test
    fun playbackWaitsForTheNetworkForAsLongAsItTakes(): Unit = runBlocking {
        // Nothing behind the first four seconds arrives. Once the network is away, every connection breaks. The server
        // does that, because Android leaves connections of a device to itself alone. Not a moment earlier: an address
        // that this device just lost looks like one of a neighbor, whom nobody may ask without a permission.
        val isGone = CountDownLatch(1)
        var isBack = false
        server.trouble = { request ->
            if (isBack || !request.isForLater) {
                null
            } else {
                isGone.await()
                MockResponse.Builder().onResponseStart(SocketEffect.CloseSocket()).build()
            }
        }
        player.open(server.at("stream/master.m3u8", host))
        player.awaitPhase(News.Status.Phase.Playing)
        player.awaitPosition(1.seconds)
        setOnline(false)
        isGone.countDown()
        // What is there plays on.
        player.awaitPosition(3.5.seconds)
        // What is on its way waits for the network by itself, for a while.
        player.awaitPhase(News.Status.Phase.Reconnecting, patience = 20.seconds)
        // Nobody counts how often that did not work, or gives up.
        delay(8.seconds)
        assertEquals(1, player.all.count { "Reconnecting" in it.toString() })
        val before = checkNotNull(player.position)
        isBack = true
        setOnline(true)
        val time = measureTime { player.awaitPhase(News.Status.Phase.Playing) }
        Log.i("XVPTest", "The network is back, and it goes on after $time")
        player.awaitPosition(before + 2.seconds)
    }

    @Test
    fun aStationWaitsForTheNetworkForAsLongAsItTakes(): Unit = runBlocking {
        player.open(sender.at("station", host))
        player.awaitPhase(News.Status.Phase.Playing)
        player.awaitPosition(2.seconds)
        setOnline(false)
        sender.breakOff()
        player.awaitPhase(News.Status.Phase.Reconnecting, patience = 20.seconds)
        // By now a server that is away would have used up all its attempts.
        delay(100.seconds)
        assertNull(player.now.failure)
        val before = checkNotNull(player.position)
        setOnline(true)
        // It goes on at once, and not only when the next attempt is due.
        val time = measureTime { player.awaitPhase(News.Status.Phase.Playing) }
        Log.i("XVPTest", "The network is back, and the station goes on after $time")
        player.awaitPosition(before + 2.seconds)
    }

    @Test
    fun nothingOpensWithoutANetworkButWhatIsHere(): Unit = runBlocking {
        val address = server.at("stream/master.m3u8", host)
        setOnline(false)
        val time = measureTime {
            player.open("http://192.0.2.1/film.mp4") // belongs to nobody
            player.awaitPhase(News.Status.Phase.Failed, patience = 20.seconds)
        }
        Log.i("XVPTest", "Without a network it fails after $time")
        assertIs<XvpException.Network>(player.now.failure)
        for (stream in listOf("live.m3u8", "radio")) {
            player.open("http://192.0.2.1/$stream")
            player.awaitPhase(News.Status.Phase.Failed, patience = 20.seconds)
            assertIs<XvpException.Network>(player.now.failure)
        }
        player.open("file:///android_asset/Clip.mp4")
        player.awaitPhase(News.Status.Phase.Playing)
        // Neither does a server on this device need one.
        player.open(server.at("Clip.mp4"))
        player.awaitPhase(News.Status.Phase.Playing)
        setOnline(true)
        player.open(address)
        player.awaitPhase(News.Status.Phase.Playing)
    }
}
