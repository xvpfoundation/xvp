package com.xvpfoundation.xvp.media3

import android.graphics.Bitmap
import android.graphics.Typeface
import android.text.Layout
import android.text.Spanned
import android.text.style.StyleSpan
import androidx.media3.common.C
import androidx.media3.common.PlaybackException
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks as Media3Tracks
import androidx.media3.common.text.Cue as Media3Cue
import com.xvpfoundation.xvp.AccessProblem
import com.xvpfoundation.xvp.Cue
import com.xvpfoundation.xvp.CueDirection
import com.xvpfoundation.xvp.CuePlacement
import com.xvpfoundation.xvp.CueStyle
import com.xvpfoundation.xvp.DynamicRange
import com.xvpfoundation.xvp.Metadata
import com.xvpfoundation.xvp.SubtitlePreference
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.VideoSize
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Tracks, subtitles and errors in the words of Media3. */
@RunWith(RobolectricTestRunner::class)
class ConversionsTest {

    private val high =
        Track.Video(
            "v1",
            mimeType = "video/hevc",
            size = VideoSize(3840, 2160),
            bitrate = 20_000_000,
            dynamicRange = DynamicRange.Hdr10,
        )
    private val low = Track.Video("v2", mimeType = "video/hevc", size = VideoSize(1280, 720), bitrate = 3_000_000)
    private val german = Track.Audio("a1", mimeType = "audio/mp4a-latm", language = "de", channels = 2)
    private val described = Track.Audio("a2", language = "de", isDescription = true)
    private val forced = Track.Subtitles("s1", mimeType = "text/vtt", language = "de", isForced = true)
    private val english = Track.Subtitles("s2", mimeType = "text/vtt", language = "en", isCaptions = true)
    private val tracks =
        Tracks(
            video = listOf(high, low),
            audio = listOf(german, described),
            subtitles = listOf(forced, english),
            currentVideo = high,
            currentAudio = german,
            unsupported = listOf(Track.Audio("a3", mimeType = "audio/vnd.dts")),
        )

    private fun Media3Tracks.group(type: Int, index: Int = 0) = groups.filter { it.type == type }[index]

    @Test
    fun aQualityIsAPartOfAGroupAndALanguageIsAGroup() = runTest {
        val stage = Stage(this) { SimulatedMedia(tracks = tracks) }
        stage.open("a")
        val shown = stage.player.currentTracks
        assertEquals(6, shown.groups.size)
        val video = shown.group(C.TRACK_TYPE_VIDEO)
        assertTrue(video.isAdaptiveSupported)
        assertTrue(video.isTrackSelected(0) && video.isTrackSelected(1))
        assertEquals(3840, video.getTrackFormat(0).width)
        assertEquals(C.COLOR_TRANSFER_ST2084, video.getTrackFormat(0).colorInfo?.colorTransfer)
        assertTrue(shown.group(C.TRACK_TYPE_AUDIO).isSelected)
        assertEquals(C.ROLE_FLAG_DESCRIBES_VIDEO, shown.group(C.TRACK_TYPE_AUDIO, 1).getTrackFormat(0).roleFlags)
        assertFalse(shown.group(C.TRACK_TYPE_AUDIO, 2).isSupported)
        assertEquals(C.SELECTION_FLAG_FORCED, shown.group(C.TRACK_TYPE_TEXT).getTrackFormat(0).selectionFlags)
    }

    @Test
    fun theMenuOfMedia3ChoosesAQualityAndGoesBackToAuto() = runTest {
        val stage = Stage(this) { SimulatedMedia(tracks = tracks) }
        stage.open("a")
        val player = stage.player
        val group = player.currentTracks.group(C.TRACK_TYPE_VIDEO)
        player.trackSelectionParameters =
            player.trackSelectionParameters
                .buildUpon()
                .setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, 1))
                .build()
        stage.pass(1.seconds)
        assertEquals(low, stage.xvp.state.value.tracks.selectedVideo)
        assertFalse(player.currentTracks.group(C.TRACK_TYPE_VIDEO).isTrackSelected(0))
        assertEquals(listOf(1), player.trackSelectionParameters.overrides.values.single().trackIndices)

        player.trackSelectionParameters =
            player.trackSelectionParameters.buildUpon().clearOverridesOfType(C.TRACK_TYPE_VIDEO).build()
        assertNull(stage.xvp.state.value.tracks.selectedVideo)

        // Somebody else can choose, too.
        stage.xvp.selectVideo(high)
        stage.settle()
        assertEquals(listOf(0), player.trackSelectionParameters.overrides.values.single().trackIndices)
    }

    @Test
    fun theMenuOfMedia3SwitchesSubtitlesOffAndOn() = runTest {
        val stage = Stage(this) { SimulatedMedia(tracks = tracks) }
        stage.open("a")
        val player = stage.player
        val group = player.currentTracks.group(C.TRACK_TYPE_TEXT, 1)
        player.trackSelectionParameters =
            player.trackSelectionParameters
                .buildUpon()
                .setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, 0))
                .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
                .build()
        assertEquals(english, stage.xvp.state.value.tracks.currentSubtitles)
        assertTrue(player.currentTracks.group(C.TRACK_TYPE_TEXT, 1).isSelected)

        // This is what "None" does there.
        player.trackSelectionParameters =
            player.trackSelectionParameters
                .buildUpon()
                .clearOverridesOfType(C.TRACK_TYPE_TEXT)
                .setIgnoredTextSelectionFlags(C.SELECTION_FLAG_FORCED.inv())
                .setPreferredTextLanguage(null)
                .setPreferredTextRoleFlags(0)
                .build()
        assertEquals(SubtitlePreference.ForcedOnly, stage.xvp.state.value.preferences.subtitles)
        assertFalse(stage.xvp.state.value.tracks.currentSubtitles == english)
    }

    @Test
    fun aDisabledKindComesBackAsItWas() = runTest {
        val stage = Stage(this) { SimulatedMedia(tracks = tracks) }
        stage.open("a")
        val player = stage.player
        val before = stage.xvp.state.value.preferences.subtitles
        fun disable(type: Int, isDisabled: Boolean) {
            player.trackSelectionParameters =
                player.trackSelectionParameters.buildUpon().setTrackTypeDisabled(type, isDisabled).build()
        }
        disable(C.TRACK_TYPE_TEXT, true)
        assertEquals(SubtitlePreference.ForcedOnly, stage.xvp.state.value.preferences.subtitles)
        assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)
        disable(C.TRACK_TYPE_TEXT, false)
        assertEquals(before, stage.xvp.state.value.preferences.subtitles)
        // XVP has no film without its picture, so it does not say so.
        disable(C.TRACK_TYPE_VIDEO, true)
        assertEquals(emptySet<Int>(), player.trackSelectionParameters.disabledTrackTypes)
    }

    @Test
    fun wishesForLanguagesAndQualityBecomePreferences() = runTest {
        val stage = Stage(this)
        stage.player.trackSelectionParameters =
            stage.player.trackSelectionParameters
                .buildUpon()
                .setPreferredAudioLanguages("de", "en")
                .setPreferredTextLanguage("en")
                .setPreferredTextRoleFlags(C.ROLE_FLAG_CAPTION)
                .setMaxVideoSize(1920, 1080)
                .setMaxVideoBitrate(5_000_000)
                .build()
        val preferences = stage.xvp.state.value.preferences
        assertEquals(listOf("de", "en"), preferences.audioLanguages)
        assertEquals(SubtitlePreference.Always(listOf("en"), prefersCaptions = true), preferences.subtitles)
        assertEquals(1080, preferences.maxHeight)
        assertEquals(5_000_000, preferences.maxBitrate)

        stage.xvp.updatePreferences { it.copy(audioLanguages = listOf("fr"), maxHeight = null) }
        stage.settle()
        assertEquals(listOf("fr"), stage.player.trackSelectionParameters.preferredAudioLanguages)
        assertEquals(Int.MAX_VALUE, stage.player.trackSelectionParameters.maxVideoHeight)
    }

    @Test
    fun aSubtitleKeepsItsLookAndItsPlace() {
        val placement = CuePlacement(x = 0.1f, y = 0.2f, anchorX = 0f, anchorY = 1f, size = 0.5f, alignment = 1f)
        val cue =
            listOf(Cue("Hello you", 1.seconds, 2.seconds, listOf(CueStyle(0, 5, isBold = true)), placement)).cueGroup()
        assertEquals(1_000_000, cue.presentationTimeUs)
        with(cue.cues.single()) {
            assertEquals("Hello you", text.toString())
            val span = (text as Spanned).getSpans(0, 9, StyleSpan::class.java).single()
            assertEquals(Typeface.BOLD, span.style)
            assertEquals(5, (text as Spanned).getSpanEnd(span))
            assertEquals(0.1f, position)
            assertEquals(Media3Cue.ANCHOR_TYPE_START, positionAnchor)
            assertEquals(0.2f, line)
            assertEquals(Media3Cue.LINE_TYPE_FRACTION, lineType)
            assertEquals(Media3Cue.ANCHOR_TYPE_END, lineAnchor)
            assertEquals(0.5f, size)
            assertEquals(Layout.Alignment.ALIGN_OPPOSITE, textAlignment)
        }
    }

    @Test
    fun twoFullScreenSubtitlePicturesGetSeparatePlaces() {
        val bitmap = Bitmap.createBitmap(2, 1, Bitmap.Config.ARGB_8888)
        val lines = listOf(false, true).map { Cue("", 1.seconds, 2.seconds, image = bitmap, isSecond = it) }
        val (first, second) = lines.cueGroup().cues
        assertEquals(0.5f, first.line)
        assertEquals(0f, second.line)
        for (cue in listOf(first, second)) {
            assertEquals(0.5f, cue.size)
            assertEquals(0.5f, cue.bitmapHeight)
            assertEquals(0.25f, cue.position)
            assertEquals(bitmap, cue.bitmap)
        }
    }

    @Test
    fun columnsThatGoToTheLeftCountFromTheRight() {
        val direction = CueDirection.VerticalLeft
        val placement = CuePlacement(x = 0.9f, y = 0f, anchorX = 1f, anchorY = 0f, direction = direction)
        with(listOf(Cue("縦", 1.seconds, 2.seconds, placement = placement)).cueGroup().cues.single()) {
            assertEquals(Media3Cue.VERTICAL_TYPE_RL, verticalType)
            assertEquals(0f, position)
            assertEquals(0.1f, line, 0.001f)
            assertEquals(Media3Cue.ANCHOR_TYPE_START, lineAnchor)
        }
    }

    @Test
    fun aPictureCoversTheWholeVideoAndPlainTextHasNoPlace() = runTest {
        val picture = Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888)
        val stage = Stage(this)
        stage.open("a")
        val cues = listOf(Cue("", 1.seconds, 2.seconds, image = picture), Cue("Hi", 1.seconds, 2.seconds))
        stage.simulation.showCues(cues)
        stage.settle()
        assertEquals(listOf("cues [null, Hi]"), stage.news())
        val (image, text) = stage.player.currentCues.cues
        assertSame(picture, image.bitmap)
        assertEquals(1f, image.size)
        assertEquals(1f, image.bitmapHeight)
        assertEquals(Media3Cue.DIMEN_UNSET, text.line)
    }

    @Test
    fun aRadioShowsWhatItPlaysAndItsNameAsTheStation() = runTest {
        val stage = Stage(this) {
            SimulatedMedia(metadata = Metadata(title = "Radio One", tags = mapOf("StreamTitle" to "A song")))
        }
        stage.open("a")
        assertEquals("A song", stage.player.mediaMetadata.title)
        assertEquals("Radio One", stage.player.mediaMetadata.station)
    }

    @Test
    fun everyErrorHasACode() {
        val codes =
            mapOf(
                XvpException.Network() to PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
                XvpException.Network(isTimeout = true) to PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT,
                XvpException.Http(404) to PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS,
                XvpException.Blocked(AccessProblem.ClearText) to
                    PlaybackException.ERROR_CODE_IO_CLEARTEXT_NOT_PERMITTED,
                XvpException.Blocked(AccessProblem.Permission) to PlaybackException.ERROR_CODE_IO_NO_PERMISSION,
                XvpException.Blocked(AccessProblem.RefusedByApp) to PlaybackException.ERROR_CODE_IO_UNSPECIFIED,
                XvpException.Unsupported(listOf("audio/vnd.dts")) to
                    PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
                XvpException.Unsupported() to PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED,
                XvpException.Damaged() to PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED,
                XvpException.Output("c2.avc") to PlaybackException.ERROR_CODE_DECODING_FAILED,
                XvpException.Storage() to PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND,
                XvpException.NativeLibrary() to PlaybackException.ERROR_CODE_FAILED_RUNTIME_CHECK,
                XvpException.Internal() to PlaybackException.ERROR_CODE_FAILED_RUNTIME_CHECK,
            )
        assertEquals(codes, codes.keys.associateWith { it.playbackException().errorCode })
        val error = XvpException.Http(404)
        assertSame(error, error.playbackException().cause)
    }
}
