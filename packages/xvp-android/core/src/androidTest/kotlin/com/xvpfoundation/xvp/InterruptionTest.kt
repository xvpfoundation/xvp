package com.xvpfoundation.xvp

import android.app.ActivityManager
import android.app.ActivityManager.RunningAppProcessInfo
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlin.random.Random
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.measureTime
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** What stops playback although the viewer wants to play: other apps, headphones, the way home, and a view that goes. */
@RunWith(AndroidJUnit4::class)
class InterruptionTest {

    private val stage = StageRule()

    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(stage)

    private val other = OtherSound()
    private val media = Media("file:///android_asset/stream/master.m3u8") // 12 seconds
    private lateinit var player: TestPlayer

    private fun play(audio: AudioOptions = AudioOptions(), hasView: Boolean = true) {
        player = TestPlayer(audio)
        if (hasView) stage.show(player)
        player.open(media)
    }

    private suspend fun awaitPlaying() {
        player.await("playing") { phase == News.Status.Phase.Playing && hold == null && ready > 0 }
    }

    /** Playback goes on for a while, and nothing else happens. */
    private suspend fun assertGoesOn() {
        val before = checkNotNull(player.position)
        player.awaitPosition(before + 1.seconds, patience = 3.seconds)
        assertNull(player.now.hold)
        assertNull(player.now.stop)
    }

    /** The clock stands. */
    private suspend fun assertStands() {
        player.awaitPhase(News.Status.Phase.Paused)
        delay(100.milliseconds) // the sound that is on its way still counts
        val before = checkNotNull(player.position)
        delay(300.milliseconds)
        assertEquals(before, player.position)
    }

    @AfterTest
    fun close(): Unit = runBlocking {
        other.stop()
        player.close()
        player.engine.awaitClosed()
    }

    @Test
    fun anAppThatStaysEndsPlayback(): Unit = runBlocking {
        play()
        awaitPlaying()
        other.start(AudioManager.AUDIOFOCUS_GAIN)
        val heard = player.await("stopped") { stop != null }
        assertEquals(1 to PauseReason.OtherApp, heard.stop)
        assertNull(heard.hold)
        assertStands()
        // The viewer wants to go on here.
        player.setPlaying(true)
        awaitPlaying()
        other.await(AudioManager.AUDIOFOCUS_LOSS)
    }

    @Test
    fun aCallHoldsPlaybackUntilItIsOver(): Unit = runBlocking {
        play()
        awaitPlaying()
        other.start(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        player.await("held") { hold == PauseReason.OtherApp }
        assertStands()
        other.stop()
        awaitPlaying()
        assertGoesOn()
    }

    @Test
    fun aPauseDuringACallCounts(): Unit = runBlocking {
        play()
        awaitPlaying()
        other.start(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        player.await("held") { hold == PauseReason.OtherApp }
        player.setPlaying(false)
        player.await("no longer held") { hold == null }
        other.stop()
        delay(500.milliseconds)
        assertEquals(News.Status.Phase.Paused, player.now.phase)
    }

    @Test
    fun whoeverPressesPlayDuringAMessageHearsTheFilm(): Unit = runBlocking {
        play()
        awaitPlaying()
        other.start(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        player.await("held") { hold == PauseReason.OtherApp }
        player.setPlaying(true)
        awaitPlaying()
        other.await(AudioManager.AUDIOFOCUS_LOSS)
    }

    @Test
    fun aShortSoundDoesNotStopAFilmButSpeech(): Unit = runBlocking {
        play()
        awaitPlaying()
        other.start(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
        assertGoesOn()
        other.stop()
        player.close()
        play(AudioOptions(AudioContent.Speech))
        awaitPlaying()
        other.start(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
        player.await("held") { hold == PauseReason.OtherApp }
        other.stop()
        awaitPlaying()
    }

    @Test
    fun othersGoOnAfterwardsIfTheAppWantsThat(): Unit = runBlocking {
        other.start(AudioManager.AUDIOFOCUS_GAIN)
        play(AudioOptions(otherAudio = OtherAudio.Pauses))
        awaitPlaying()
        other.await(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)
        player.setPlaying(false)
        other.await(AudioManager.AUDIOFOCUS_GAIN)
        player.setPlaying(true)
        other.await(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)
        player.seek(11.seconds)
        player.awaitPhase(News.Status.Phase.Ended)
        other.await(AudioManager.AUDIOFOCUS_GAIN)
    }

    @Test
    fun aFilmThatNobodyHearsLeavesOthersAlone(): Unit = runBlocking {
        other.start(AudioManager.AUDIOFOCUS_GAIN)
        player = TestPlayer()
        stage.show(player)
        player.engine.send(Command.SetVolume(0.0))
        player.open(media)
        awaitPlaying()
        assertGoesOn()
        assertEquals(AudioManager.AUDIOFOCUS_GAIN, other.now)
        // And does not wait for them once somebody wants to hear it.
        player.engine.send(Command.SetVolume(1.0))
        other.await(AudioManager.AUDIOFOCUS_LOSS)
        assertGoesOn()
        player.engine.send(Command.SetVolume(0.0))
        other.start(AudioManager.AUDIOFOCUS_GAIN)
        assertGoesOn()
    }

    @Test
    fun headphonesThatGoAwayPauseBeforeTheSpeakerIsHeard(): Unit = runBlocking {
        play()
        awaitPlaying()
        delay(200.milliseconds) // it listens only while there is something to hear
        val time = measureTime {
            rootShell("am broadcast --receiver-foreground -a ${AudioManager.ACTION_AUDIO_BECOMING_NOISY}")
            player.await("stopped") { stop != null }
        }
        Log.i("XVPTest", "Headphones are gone, and it stands after $time")
        assertEquals(1 to PauseReason.Disconnected, player.now.stop)
        assertStands()
        player.setPlaying(true)
        awaitPlaying()
    }

    @Test
    fun theWayHomeHoldsPlaybackUntilTheViewerIsBack(): Unit = runBlocking {
        play()
        awaitPlaying()
        stage.leave()
        player.await("held") { hold == PauseReason.Background }
        assertStands()
        stage.comeBack()
        awaitPlaying()
        assertGoesOn()
    }

    /** Android counts an app under test like one with a foreground service, such as for a download. */
    @Test
    fun aForegroundServiceDoesNotKeepSoundGoingBehindTheHomeScreen(): Unit = runBlocking {
        play(hasView = false)
        awaitPlaying()
        stage.leave()
        player.await("held") { hold == PauseReason.Background }
        val process = RunningAppProcessInfo().also(ActivityManager::getMyMemoryState)
        assertEquals(RunningAppProcessInfo.IMPORTANCE_FOREGROUND_SERVICE, process.importance)
        assertStands()
        stage.comeBack()
        awaitPlaying()
        assertGoesOn()
    }

    @Test
    fun aScreenThatIsOffHoldsPlayback(): Unit = runBlocking {
        play()
        awaitPlaying()
        try {
            val _ = shell("input keyevent KEYCODE_SLEEP")
            player.await("held") { hold == PauseReason.Background }
        } finally {
            val _ = shell("input keyevent KEYCODE_WAKEUP")
            val _ = shell("wm dismiss-keyguard")
        }
        awaitPlaying()
    }

    @Test
    fun aVideoGoesOnBehindOtherAppsIfTheAppWantsThat(): Unit = runBlocking {
        play()
        player.engine.setPlaysInBackground(true)
        awaitPlaying()
        stage.leave()
        delay(1.seconds) // longer than a place can be gone
        assertGoesOn()
        stage.comeBack()
        delay(500.milliseconds)
        assertGoesOn()
    }

    @Test
    fun aVideoWaitsForAPlaceThatIsGone(): Unit = runBlocking {
        play()
        awaitPlaying()
        val surface = stage.activity.view.holder.surface
        player.engine.show(null)
        player.await("held") { hold == PauseReason.Background }
        assertStands()
        player.engine.show(surface)
        awaitPlaying()
        // Another place takes over, as after a turn of the device. Nobody notices that.
        val before = player.all.size
        player.engine.show(null)
        delay(300.milliseconds)
        player.engine.show(surface)
        delay(1.seconds)
        assertTrue(player.all.drop(before).none { "held" in it.toString() })
        assertGoesOn()
    }

    @Test
    fun aVideoWithoutAPlaceIsHeard(): Unit = runBlocking {
        play(hasView = false)
        awaitPlaying()
        assertGoesOn()
    }

    @Test
    fun aPlaceCanComeAndGoAtAnyMoment(): Unit = runBlocking {
        play()
        val surface = stage.activity.view.holder.surface
        val random = Random(7)
        repeat(60) { round ->
            player.engine.show(if (round % 2 == 0) null else surface)
            when (random.nextInt(5)) {
                0 -> player.seek(random.nextInt(9).seconds)
                1 -> player.open(media, plays = true)
                2 -> player.setPlaying(random.nextBoolean())
                else -> Unit
            }
            delay(random.nextLong(120).milliseconds)
        }
        player.engine.show(surface)
        player.setPlaying(true)
        player.seek(2.seconds)
        player.await("playing") { phase == News.Status.Phase.Playing && hold == null }
        player.awaitReady()
        assertGoesOn()
        assertNull(player.now.failure)
    }

    @Test
    fun aRefusalOfAndroidStopsPlayback(): Unit = runBlocking {
        val app = InstrumentationRegistry.getInstrumentation().targetContext.packageName
        player = TestPlayer()
        stage.show(player)
        try {
            // Since Android 17 this is what every app gets that nobody sees.
            val _ = shell("cmd appops set $app TAKE_AUDIO_FOCUS deny")
            player.open(media)
            player.await("stopped") { stop != null }
            assertEquals(1 to PauseReason.NotAllowed, player.now.stop)
            assertStands()
        } finally {
            val _ = shell("cmd appops set $app TAKE_AUDIO_FOCUS allow")
        }
        player.setPlaying(true)
        awaitPlaying()
    }
}

/** Sound that is not ours. For Android each request with a listener of its own is like another app. */
internal class OtherSound {
    private val manager =
        InstrumentationRegistry.getInstrumentation().targetContext.getSystemService(AudioManager::class.java)
    private val change = MutableStateFlow(0)
    private var request: AudioFocusRequest? = null

    /** The last thing that Android has said. */
    val now: Int
        get() = change.value

    fun start(gain: Int) {
        stop()
        change.value = AudioManager.AUDIOFOCUS_GAIN
        val request =
            AudioFocusRequest.Builder(gain)
                .setOnAudioFocusChangeListener({ change.value = it }, Handler(Looper.getMainLooper()))
                .build()
        this.request = request
        assertEquals(AudioManager.AUDIOFOCUS_REQUEST_GRANTED, manager.requestAudioFocus(request))
    }

    fun stop() {
        request?.let { val _ = manager.abandonAudioFocusRequest(it) }
        request = null
    }

    suspend fun await(wanted: Int): Unit = withTimeout(5.seconds) { val _ = change.first { it == wanted } }
}
