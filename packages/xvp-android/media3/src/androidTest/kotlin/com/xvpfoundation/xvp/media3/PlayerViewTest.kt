@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Rect
import android.os.Build
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.TextView
import androidx.annotation.OptIn
import androidx.core.graphics.createBitmap
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.DefaultTrackNameProvider
import androidx.media3.ui.PlayerView
import androidx.media3.ui.R
import androidx.media3.ui.SubtitleView
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.xvpfoundation.xvp.ByteSource
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.SubtitlePreference
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.withBytes
import java.io.InputStream
import java.time.Instant
import java.util.concurrent.ConcurrentHashMap
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith

/** The player view of Media3 that an app already has, with a player of XVP and real files behind it. */
@RunWith(AndroidJUnit4::class)
class PlayerViewTest {

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context: Context = instrumentation.targetContext

    /** What a server has that is only in here: these lists, and beside them the files of the assets. */
    private val lists = ConcurrentHashMap<String, String>()
    private val server =
        MediaLoader.System.withBytes("https") { address ->
            val name = address.removePrefix(SERVER)
            ByteSource(lists[name]?.encodeToByteArray() ?: context.assets.open(name).use(InputStream::readBytes))
        }
    private val xvp = XvpPlayer(context, loader = server)
    private lateinit var activity: ScreenActivity
    private lateinit var view: PlayerView
    private lateinit var player: Player

    @BeforeTest
    fun show() {
        val intent = Intent(context, ScreenActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        activity = instrumentation.startActivitySync(intent) as ScreenActivity
        instrumentation.onMain {
            player = xvp.asMedia3Player()
            view = PlayerView(activity)
            view.controllerShowTimeoutMs = 0
            view.setShowSubtitleButton(true)
            view.player = player
            activity.setContentView(view)
        }
    }

    @AfterTest
    fun close(): Unit = runBlocking {
        instrumentation.onMain {
            view.player = null
            player.release()
            activity.finish()
        }
        xvp.close()
        xvp.awaitClosed()
    }

    private fun play(address: String) = instrumentation.onMain {
        player.setMediaItem(MediaItem.fromUri(address))
        player.prepare()
        player.play()
    }

    private fun press(button: Int) = instrumentation.onMain {
        view.showController()
        assertTrue(view.findViewById<View>(button).performClick())
    }

    /** Presses the line of a menu, in the way of somebody who cannot see it. */
    @IgnorableReturnValue
    private suspend fun choose(name: String) = awaitHere<Boolean>("the line $name in the menu") {
        val lines = instrumentation.uiAutomation.rootInActiveWindow?.findAccessibilityNodeInfosByText(name).orEmpty()
        val line = lines.firstOrNull { it.text?.toString() == name }
        generateSequence(line) { it.parent }
            .firstOrNull { it.isClickable }
            ?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true
    }

    private fun name(type: Int, index: Int): String = instrumentation.onMain {
        val group = player.currentTracks.groups.filter { it.type == type }[index]
        DefaultTrackNameProvider(activity.resources).getTrackName(group.getTrackFormat(0))
    }

    @Test
    fun thePictureComesAndTheButtonsWork(): Unit = runBlocking {
        play("file:///android_asset/Clip.mp4")
        val shutter = instrumentation.onMain { view.findViewById<View>(R.id.exo_shutter) }
        instrumentation.await("the picture") { shutter.visibility == View.INVISIBLE && player.isPlaying }
        press(R.id.exo_play_pause)
        instrumentation.await("the pause") { !player.isPlaying && !xvp.state.value.isPlaying }
        assertEquals("00:04", instrumentation.onMain { view.findViewById<TextView>(R.id.exo_duration).text })
        press(R.id.exo_play_pause)
        instrumentation.await("the end") { player.playbackState == Player.STATE_ENDED }
        // This button of the view seeks to the beginning first.
        press(R.id.exo_play_pause)
        instrumentation.await<Boolean>("the film again") { player.isPlaying && player.currentPosition < 3_000 }
    }

    @Test
    fun theMenusChooseSubtitlesAndLanguages(): Unit = runBlocking {
        play("file:///android_asset/Tracks.mkv")
        instrumentation.await("the tracks") { player.isPlaying && !player.currentTracks.isEmpty }
        instrumentation.onMain { player.repeatMode = Player.REPEAT_MODE_ONE }
        val words = name(C.TRACK_TYPE_TEXT, 0)
        press(R.id.exo_subtitle)
        choose(words)
        awaitHere("the subtitles") { xvp.state.value.tracks.currentSubtitles }
        press(R.id.exo_subtitle)
        choose(context.getString(R.string.exo_track_selection_none))
        awaitHere("no subtitles") { xvp.state.value.preferences.subtitles == SubtitlePreference.ForcedOnly }

        assertEquals("en", xvp.state.value.tracks.currentAudio?.language)
        press(R.id.exo_settings)
        choose(context.getString(R.string.exo_track_selection_title_audio))
        choose(name(C.TRACK_TYPE_AUDIO, 1))
        awaitHere("the other language") { xvp.state.value.run { tracks.currentAudio?.language == "fr" && isPlaying } }
        assertEquals("fr", xvp.state.value.preferences.audioLanguages.first())
    }

    @Test
    fun aSubtitleThatIsAPictureIsWhereTheFilePutsItToThePixel(): Unit = runBlocking {
        for (file in listOf("sup.mkv", "dvdsub.mkv", "dvbsub.mkv")) {
            instrumentation.onMain { player.repeatMode = Player.REPEAT_MODE_ONE }
            play("file:///android_asset/$file")
            val track = awaitHere("the tracks of $file") { xvp.state.value.tracks.subtitles.firstOrNull() }
            xvp.selectSubtitles(track)
            val (cues, whole) = instrumentation.await("a picture in $file") {
                val image = xvp.cues.value.firstOrNull()?.image
                player.currentCues.cues.takeIf { it.isNotEmpty() && image != null }?.to(assertNotNull(image))
            }
            val bitmap = assertNotNull(cues.single().bitmap)
            assertTrue(bitmap.allocationByteCount < whole.allocationByteCount / 2, "${bitmap.width}x${bitmap.height}")
            val drawn = createBitmap(whole.width, whole.height)
            instrumentation.onMain {
                val words = SubtitleView(activity)
                fun exactly(length: Int) = View.MeasureSpec.makeMeasureSpec(length, View.MeasureSpec.EXACTLY)
                words.measure(exactly(whole.width), exactly(whole.height))
                words.layout(0, 0, whole.width, whole.height)
                words.setCues(cues)
                words.draw(Canvas(drawn))
            }
            assertEquals(whole.seen(), drawn.seen(), file)
        }
    }

    /** The smallest box around everything that is not empty. */
    private fun Bitmap.seen(): Rect {
        val pixels = IntArray(width * height).also { getPixels(it, 0, width, 0, 0, width, height) }
        val places = pixels.indices.filter { pixels[it] ushr 24 > 0 }
        val columns = places.map { it % width }
        return Rect(columns.min(), places.first() / width, columns.max(), places.last() / width)
    }

    @Test
    fun whatCannotPlayHasACodeThatAppsKnow(): Unit = runBlocking {
        val codes =
            buildMap {
                put("file:///android_asset/Missing.mp4", PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND)
                put("file:///android_asset/stream/tiles.jpg", PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) { // Older ones allow it.
                    put("http://films.invalid/film.mp4", PlaybackException.ERROR_CODE_IO_CLEARTEXT_NOT_PERMITTED)
                }
            }
        for ((address, code) in codes) {
            play(address)
            val error = instrumentation.await("the error of $address") { player.playerError }
            assertEquals(PlaybackException.getErrorCodeName(code), error.errorCodeName, address)
            assertEquals(Player.STATE_IDLE, instrumentation.onMain { player.playbackState })
        }
        // And then everything is as before.
        play("file:///android_asset/Clip.mp4")
        instrumentation.await<Boolean>("a good one") { player.isPlaying && player.playerError == null }
    }

    /** The address of the stream of 12 seconds, with one quality and with something else in its list. */
    private fun stream(change: (String) -> String): String {
        val list = context.assets.open("stream/low.m3u8").use(InputStream::readBytes).decodeToString()
        lists["stream/changed.m3u8"] = change(list)
        return "${SERVER}stream/changed.m3u8"
    }

    @Test
    fun anAdHoldsTheFilmAndNobodyCanSeekPastIt(): Unit = runBlocking {
        val date = "#EXT-X-PROGRAM-DATE-TIME:2026-12-24T04:00:00Z"
        val ad =
            "#EXT-X-DATERANGE:CLASS=\"com.apple.hls.interstitial\",ID=\"ad\",START-DATE=\"2026-12-24T04:00:02Z\"," +
                "X-ASSET-URI=\"${SERVER}Tracks.mkv\",X-RESUME-OFFSET=0"
        play(stream { it.replace("#EXT-X-MAP", "$date\n$ad\n#EXT-X-MAP") })
        instrumentation.await("the ad") { player.isPlayingAd && player.isPlaying }
        instrumentation.onMain {
            assertEquals(0, player.currentAdGroupIndex)
            assertEquals(0, player.currentAdIndexInAdGroup)
            assertTrue(player.duration in 3_900..4_100, "The ad takes ${player.duration}")
            assertTrue(player.contentPosition in 1_900..2_100, "The film is at ${player.contentPosition}")
            assertTrue(player.contentDuration in 11_900..12_100, "The film takes ${player.contentDuration}")
            assertFalse(player.isCommandAvailable(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM))
            player.seekTo(11_000)
            assertTrue(player.isPlayingAd)
        }
        instrumentation.await("the film after it") { !player.isPlayingAd && player.isPlaying }
        instrumentation.onMain {
            assertTrue(player.currentPosition in 1_900..4_000, "It goes on at ${player.currentPosition}")
            assertTrue(player.isCommandAvailable(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM))
        }
    }

    @Test
    fun aLiveStreamHasAWindowAndGoesBackToItsEdge(): Unit = runBlocking {
        val start = Instant.now().minusSeconds(12)
        play(
            stream {
                it.replace("#EXT-X-PLAYLIST-TYPE:VOD\n", "")
                    .replace("#EXT-X-ENDLIST", "")
                    .replace("#EXT-X-MAP", "#EXT-X-PROGRAM-DATE-TIME:$start\n#EXT-X-MAP")
            }
        )
        instrumentation.await("the live picture") { player.isPlaying && player.isCurrentMediaItemLive }
        instrumentation.onMain {
            assertTrue(player.isCurrentMediaItemDynamic)
            assertTrue(player.isCurrentMediaItemSeekable)
            assertTrue(player.duration in 11_900..12_100, "The window has ${player.duration}")
            assertTrue(player.currentPosition > 3_000, "It begins at ${player.currentPosition}")
            // The clock of the stream and that of this device are the same here.
            val offset = player.currentLiveOffset
            assertTrue(offset in 500..11_000, "It is $offset behind")
            player.seekTo(0)
        }
        instrumentation.await("the begin of the window") { player.isPlaying && player.currentPosition in 0..1_500 }
        instrumentation.onMain { player.seekToDefaultPosition() }
        instrumentation.await<Boolean>("the edge") { player.isPlaying && player.currentPosition > 3_000 }
    }

    private companion object {
        const val SERVER = "https://films.test/"
    }
}
