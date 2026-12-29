package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue

class OfferedTest {

    @Test
    fun aQualityBecomesATrack() {
        val track = offer(pictures = listOf(picture(1920 to 1080, 5_000_000, frameRate = 23.976))).video.single()
        assertEquals(VideoSize(1920, 1080), track.size)
        assertEquals(5_000_000, track.bitrate)
        assertEquals(23.976f, track.frameRate)
        assertEquals("video/avc", track.mimeType)
        assertEquals(DynamicRange.Sdr, track.dynamicRange)
    }

    @Test
    fun whatNobodyKnowsIsNull() {
        val offered =
            offer(
                pictures = listOf(Quality(null, null, null, 0, null, null, null, Quality.Range.Sdr, false)),
                sounds = listOf(Quality(null, null, null, 0, null, null, null, Quality.Range.Sdr, false)),
                subtitles = listOf(Subtitle(null, null, "", false, false, null)),
            )
        val video = offered.video.single()
        assertNull(video.bitrate)
        assertNull(video.size)
        assertNull(video.mimeType)
        val audio = offered.audio.single()
        assertNull(audio.bitrate)
        assertNull(audio.channels)
        assertNull(audio.mimeType)
        assertNull(offered.subtitles.single().mimeType)
    }

    @Test
    fun aNameThatOnlyRepeatsTheSizeSaysNothing() {
        val names = listOf("1920x800", "Director's cut").map { picture(1920 to 800, 1).copy(label = it) }
        assertEquals(setOf(null, "Director's cut"), offer(names).video.map { it.label }.toSet())
    }

    @Test
    fun theBestPictureComesFirst() {
        val offered =
            offer(
                listOf(
                    picture(640 to 360, 1_000_000),
                    picture(1920 to 1080, 4_000_000),
                    picture(null, 9_000_000),
                    picture(1920 to 1080, 8_000_000),
                )
            )
        assertEquals(listOf(8_000_000L, 4_000_000L, 1_000_000L, 9_000_000L), offered.video.map { it.bitrate })
        // Rust still means the places in its own list.
        assertEquals(4_000_000, offered.video(1)?.bitrate)
        assertEquals(listOf(3, 1, 0, 2), offered.video.map { offered.place(it) })
        assertNull(offered.video(4))
    }

    @Test
    fun theDynamicRangeHasTheNameThatPeopleKnow() {
        fun rangeOf(range: Quality.Range, codec: String) =
            offer(listOf(picture(1920 to 1080, 1, codec).copy(range = range))).video.single().dynamicRange
        assertEquals(DynamicRange.Hdr10, rangeOf(Quality.Range.Pq, "hvc1.2.4.L153.b0"))
        assertEquals(DynamicRange.Hlg, rangeOf(Quality.Range.Hlg, "hvc1.2.4.L153.b0"))
        assertEquals(DynamicRange.DolbyVision, rangeOf(Quality.Range.Pq, "dvh1.05.06"))
        assertEquals(DynamicRange.Sdr, rangeOf(Quality.Range.Sdr, "avc1.64001f"))
    }

    @Test
    fun anIdIsTheSameAfterANewConnection() {
        val first = offer(all.pictures, all.sounds, all.subtitles)
        val second = offer(all.pictures.reversed(), all.sounds, all.subtitles)
        assertEquals(first.video.map { it.id }, second.video.map { it.id })
        assertEquals(first.audio, second.audio)
        assertEquals(first.subtitles, second.subtitles)
    }

    @Test
    fun noTwoTracksHaveTheSameId() {
        val twice =
            offer(
                all.pictures + all.pictures,
                all.sounds + all.sounds,
                all.subtitles + all.subtitles,
                missing = all.pictures + all.sounds,
            )
        val ids = twice.run { video + audio + subtitles + unsupported }.map { it.id }
        assertEquals(ids.size, ids.toSet().size)
        for (track in twice.audio) assertSame(track, twice.same(track))
        assertEquals(twice.audio.indices.toList(), twice.audio.map { twice.place(it) })
    }

    @Test
    fun whatNothingDecodesCanBeSeenButHasNoPlace() {
        val dolby = picture(3840 to 2160, 9_000_000, codec = "dvh1.05.06")
        val dts = Quality("Kommentar", "audio/mp4; codecs=\"dts\"", "de", 0, null, null, 6, Quality.Range.Sdr, false)
        // Rust has no name for this codec, and says only which of the two it is.
        val unknown = Quality(null, "audio/mp4", null, 0, null, null, null, Quality.Range.Sdr, false)
        val offered = offer(all.pictures, all.sounds, missing = listOf(dolby, dts, unknown))
        val (video, audio, other) = offered.unsupported
        assertEquals("video/dolby-vision", (video as Track.Video).mimeType)
        assertEquals(VideoSize(3840, 2160), video.size)
        assertEquals("audio/vnd.dts", (audio as Track.Audio).mimeType)
        assertEquals("de", audio.language)
        assertNull((other as Track.Audio).mimeType)
        assertEquals(offer(all.pictures, all.sounds).video, offered.video)
        assertEquals(offer(all.pictures, all.sounds).audio, offered.audio)
        for (track in offered.unsupported) assertNull(offered.place(track))
    }

    /** A log shows only the last part of what looks like an address. */
    @Test
    fun anIdCanBeReadInALog() {
        for (track in offer(all.pictures, all.sounds, all.subtitles).run { video + audio + subtitles }) {
            assertFalse('/' in track.id, track.id)
        }
    }

    @Test
    fun aTrackThatIsNotThereHasNoPlace() {
        val offered = offer(all.pictures, all.sounds, all.subtitles)
        assertNull(offered.place(Track.Audio("other")))
        assertNull(offered.place(Track.Video("other")))
        assertNull(offered.place(Track.Subtitles("other")))
        assertNull(offered.same(Track.Audio("other")))
        assertNull(Offered().place(offered.audio[0]))
    }

    @Test
    fun anEngineOfferingOnlyOneTrackStillAcceptsAnExternalFile() {
        val offered = offer(subtitles = all.subtitles)
        assertEquals(listOf(false, false, true), offered.subtitles.map { offered.canBeSecond(it) })
        assertFalse(offered.canBeSecond(Track.Subtitles("other")))
    }

    @Test
    fun bothSlotsAcceptPicturesAndAdaptivePlaylistsButNeverOfferForcedTextAsASecondLanguage() {
        val codecs = listOf("hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle", "webvtt", "wvtt", "ttml", "stpp")
        val extra = codecs.map { all.subtitles.first().copy(codec = it) }
        val offered = all.copy(twoSubtitles = true, subtitles = extra + all.subtitles).tracks()
        assertEquals(codecs.size + 3, offered.subtitles.size)
        assertEquals(List(codecs.size + 1) { true } + listOf(false, true), offered.subtitles.map(offered::canBeSecond))
    }

    @Test
    fun aQuickTimeCaptionTrackCanBeTheSecondLanguageOfAFilm() {
        val caption = Subtitle(null, "de", "eia_608", isForced = false, isCaptions = true, service = null)
        val offered = all.copy(twoSubtitles = true, subtitles = listOf(caption)).tracks()
        val track = offered.subtitles.single()
        assertTrue(offered.canBeSecond(track))
        assertTrue(track.isCaptions)
        assertEquals("application/cea-608", track.mimeType)
    }

    @Test
    fun captionsDiscoveredInTheVideoJoinTheMenuWithoutMovingALearnersChoice() {
        val choices = Choices()
        choices.offer(all.tracks())
        choices.subtitles = choices.tracks().subtitles.first()
        choices.second = choices.tracks().subtitles.last()
        val captions =
            listOf("cea608" to "CC1", "cea708" to "SERVICE1", "dvb_teletext" to "888").map { (codec, service) ->
                Subtitle(service, "de", codec, isForced = false, isCaptions = true, service = service)
            }
        val more = all.copy(twoSubtitles = true, subtitles = all.subtitles.take(2) + captions + all.subtitles.last())
        choices.offer(more.tracks())
        val tracks = choices.tracks()
        assertEquals(6, tracks.subtitles.size)
        assertEquals(5, choices.showSubtitles().second)
        assertEquals(tracks.subtitles.last(), tracks.secondSubtitles)
        val new = tracks.subtitles.subList(2, 5)
        assertTrue(new.all { it.isCaptions && choices.offered.canBeSecond(it) })
        val stream = more.copy(twoSubtitles = false).tracks()
        assertEquals(listOf(false, false, true, true, false, true), stream.subtitles.map(stream::canBeSecond))
        val separate = offer(subtitles = captions.map { it.copy(service = null) })
        assertTrue(separate.subtitles.none(separate::canBeSecond))
        choices.second = new.last()
        choices.offer(all.tracks())
        assertNull(choices.tracks().secondSubtitles)
    }

    @Test
    fun aCodecHasTheNameThatAndroidHasForIt() {
        fun picture(codecs: String) = androidType("video/mp4; codecs=\"$codecs\"", Lane.Picture)
        fun sound(codecs: String) = androidType("audio/mp4; codecs=\"$codecs\"", Lane.Sound)
        assertEquals("video/avc", picture("avc1.64001f,mp4a.40.2"))
        assertEquals("video/avc", picture("mp4a.40.2, avc1.64001f"))
        assertEquals("audio/mp4a-latm", sound("avc1.64001f,mp4a.40.2"))
        assertEquals("video/hevc", picture("hev1.1.6.L93.B0"))
        assertEquals("video/av01", picture("av01.0.08M.08"))
        assertEquals("video/x-vnd.on2.vp9", picture("vp09.00.10.08"))
        assertEquals("audio/mpeg", sound("mp4a.69"))
        assertEquals("audio/mpeg", sound("mp4a.6B"))
        assertEquals("audio/eac3", sound("ec-3"))
        assertEquals("audio/ac4", sound("ac-4.02.01.00"))
        assertEquals("audio/flac", sound("fLaC"))
        assertEquals("audio/opus", sound("Opus"))
        assertEquals("audio/x-wavpack", sound("wavpack"))
        assertEquals("audio/mpeg", androidType("audio/mpeg", Lane.Sound))
        assertNull(androidType("video/mp4", Lane.Picture))
        assertNull(androidType("video/mp4; codecs=\"wxyz\"", Lane.Picture))
        assertNull(androidType(null, Lane.Sound))
    }

    @Test
    fun theSameListComesBack() {
        val offered = offer(all.pictures, all.sounds, all.subtitles)
        val tracks = Tracks(video = offered.video, audio = offered.audio, subtitles = offered.subtitles)
        assertSame(offered.video, tracks.video)
        assertSame(offered.audio, tracks.audio)
        assertSame(offered.subtitles, tracks.subtitles)
    }

    @Test
    fun soundSaysWhatItIs() {
        val (english, commentary) = offer(sounds = all.sounds).audio
        assertEquals("en", english.language)
        assertEquals(6, english.channels)
        assertFalse(english.isDescription)
        assertTrue(commentary.isDescription)
        assertNotEquals(english.id, commentary.id)
    }

    private val all =
        News.Offer(
            item = 1,
            pictures = listOf(picture(1920 to 1080, 5_000_000), picture(1280 to 720, 2_000_000)),
            sounds =
                listOf(
                    Quality("English", "audio/mp4; codecs=\"ec-3\"", "en", 0, null, null, 6, Quality.Range.Sdr, false),
                    Quality("English", "audio/mp4; codecs=\"ec-3\"", "en", 0, null, null, 6, Quality.Range.Sdr, true),
                ),
            subtitles =
                listOf(
                    Subtitle("English", "en", "webvtt", isForced = false, isCaptions = true, service = null),
                    Subtitle("English", "en", "webvtt", isForced = true, isCaptions = false, service = null),
                    Subtitle("Deutsch", "de", "", isForced = false, isCaptions = false, service = null),
                ),
        )

    private fun offer(
        pictures: List<Quality> = emptyList(),
        sounds: List<Quality> = emptyList(),
        subtitles: List<Subtitle> = emptyList(),
        missing: List<Quality> = emptyList(),
    ): Offered = News.Offer(1, pictures, sounds, subtitles, missing).tracks()

    private fun picture(
        size: Pair<Int, Int>?,
        bitrate: Long,
        codec: String = "avc1.64001f",
        frameRate: Double? = null,
    ): Quality =
        Quality(null, "video/mp4; codecs=\"$codec\"", null, bitrate, size, frameRate, null, Quality.Range.Sdr, false)
}
