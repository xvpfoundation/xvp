package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Duration.Companion.seconds

/** Rust has a test that reads the same file, so the two sides cannot drift apart. */
@OptIn(InternalXvpApi::class)
class MessagesTest {

    /**
     * Each part of the file: what Kotlin tells Rust, what it tells about the device, and what Rust tells Kotlin. Then
     * what Kotlin tells a download, and what that answers.
     */
    private val parts =
        MessagesTest::class.java.getResource("/messages.txt")!!.readText().trim().split("\n\n").map { part ->
            part.lines().filterNot { it.startsWith('#') }.associate { line ->
                line.substringBefore(' ') to line.substringAfter(' ').hexToByteArray()
            }
        }

    @Test
    fun rustUnderstandsUs() {
        val sent = parts[0]
        assertEquals(sent.keys, commands.keys)
        for ((name, command) in commands) {
            assertEquals(sent.getValue(name).toHexString(), command.encode().toHexString(), name)
        }
    }

    @Test
    fun rustUnderstandsWhatTheDeviceDecodes() {
        val device =
            DeviceInfo(
                level = 37,
                names = listOf("Google", "Pixel 10", "frankel"),
                refreshOffset = -1_000_000,
                decoders =
                    listOf(
                        DeviceInfo.Decoder(
                            name = "c2.vendor.hevc.decoder",
                            mimeType = "video/HEVC",
                            isSoftware = false,
                            isAdaptive = true,
                            width = 8192,
                            height = 4320,
                            profiles = mapOf(1 to 0x1000000, 2 to 0x400000),
                        ),
                        DeviceInfo.Decoder(
                            name = "c2.android.aac.decoder",
                            mimeType = "audio/mp4a-latm",
                            isSoftware = true,
                            isAdaptive = false,
                            width = 0,
                            height = 0,
                            profiles = emptyMap(),
                        ),
                    ),
            )
        assertEquals(parts[1].getValue("device").toHexString(), device.encode().toHexString())
    }

    @Test
    fun weUnderstandRust() {
        val told = parts[2]
        assertEquals(told.keys, news.keys + images.keys)
        for ((name, expected) in news) assertEquals(expected, News.decode(told.getValue(name)), name)
        for ((name, check) in images) check(checkNotNull(News.decode(told.getValue(name))) { name })
    }

    @Test
    fun aFilmOffersTwoSubtitleTracks() {
        val message = parts[2].getValue("offer").copyOf()
        message[0] = 30
        val offer = assertIs<News.Offer>(news.getValue("offer"))
        assertEquals(offer.copy(twoSubtitles = true), News.decode(message))
    }

    @Test
    fun aDamagedMessageMeansNothing() {
        // Each one is an error in the log.
        withLogger({ _, _, _ -> }) {
            for ((name, message) in parts[2]) {
                for (size in message.indices) assertNull(News.decode(message.copyOf(size)), "$size bytes of $name")
                assertNull(News.decode(message + 0), "$name with a byte more")
            }
        }
    }

    @Test
    fun rustUnderstandsWhatADownloadTellsAndAsks() {
        val state = byteArrayOf(1, -1)
        val questions =
            mapOf(
                "load-new" to
                    Origin.New("https://example.com/ä.m3u8", 720, audio = listOf("de"), subtitles = listOf("en", "fr"))
                        .encode(),
                "load-new-all" to Origin.New("a.mp4", null, emptyList(), emptyList()).encode(),
                "load-state" to Origin.State(state).encode(),
                "load-complete" to Origin.Complete(state).encode(),
                "load-found" to Question.Found("video.mp4", 5_000_000_000).encode(),
                "load-renew" to Question.Renew("https://example.com/b").encode(),
                "load-next" to Question.Next(90.seconds).encode(),
                "load-received" to
                    Question.Received("manifest.0", "#EXTM3U".encodeToByteArray(), "https://example.com/b", total = 7)
                        .encode(),
                "load-stored" to Question.Stored("video.mp4", 5_000_000_000, total = null).encode(),
                "load-lost" to Question.Failed("a", Question.Failure.Lost, 1.seconds).encode(),
                "load-timeout" to Question.Failed("a", Question.Failure.Timeout, 1.seconds).encode(),
                "load-status" to Question.Failed("a", Question.Failure.Http(404, wait = null), 1.seconds).encode(),
                "load-busy" to Question.Failed("a", Question.Failure.Http(503, 5.seconds), 1.seconds).encode(),
                "load-refused" to Question.Failed("a", Question.Failure.Refused, 1.seconds).encode(),
                "load-damaged" to Question.Failed("a", Question.Failure.Damaged, 1.seconds).encode(),
                "load-progress" to Question.Progress(arriving = 1000, free = 5_000_000_000).encode(),
                "load-find" to Question.Find("https://example.com/b", first = 5, last = 5_000_000_000).encode(),
                "load-find-rest" to Question.Find("https://example.com/b", first = 0, last = null).encode(),
            )
        assertEquals(parts[3].mapValues { it.value.toHexString() }, questions.mapValues { it.value.toHexString() })
    }

    @Test
    fun weUnderstandWhatADownloadAnswers() {
        val answers = parts[4]
        fun load(name: String, purpose: RequestPurpose, range: LongRange? = null, isFile: Boolean = true) =
            DownloadStep.Load(name, "https://example.com/b", range, purpose, isFile)
        val steps =
            mapOf(
                "step-wait" to DownloadStep.Wait(until = null),
                "step-wait-until" to DownloadStep.Wait(until = 2.seconds),
                "step-complete" to DownloadStep.Complete,
                "step-read" to load("manifest.0", RequestPurpose.Manifest, isFile = false),
                "step-store" to load("video.mp4", RequestPurpose.Media, 16L..5_000_000_000),
                "step-store-key" to load("key.bin", RequestPurpose.Key),
                "step-store-subtitles" to load("text.vtt", RequestPurpose.Subtitles),
                "step-store-preview" to load("preview.jpg", RequestPurpose.Thumbnail),
                "step-delete" to DownloadStep.Delete("video.mp4"),
            )
        fun step(name: String) = decodeStep(answers.getValue(name), Trouble(isLocal = false)::explain)
        for ((name, expected) in steps) assertEquals(expected, step(name), name)
        val write = assertIs<DownloadStep.Write>(step("step-write"))
        assertEquals("download.xvp", write.name)
        assertContentEquals(byteArrayOf(1, -1), write.body)
        assertEquals("download.live", assertIs<DownloadStep.Stop>(step("step-stop")).error.code)
        assertEquals("http.404", assertIs<DownloadStep.Stop>(step("step-stop-http")).error.code)
        assertEquals(DownloadProgress(1000, 5_000_000_000, 0.25f, fits = true), decodeProgress(answers.getValue("progress")))
        assertEquals(DownloadProgress(0, null, 0f, fits = false), decodeProgress(answers.getValue("progress-new")))
        val stored = listOf(StoredFile.Part("a.mp4", 5L..9), StoredFile.Part("b.mp4", 0L..3))
        assertEquals(StoredFile(5_000_000_000, stored), decodeStoredFile(answers.getValue("parts")))
        assertEquals(StoredFile(16, emptyList()), decodeStoredFile(answers.getValue("parts-none")))
    }

    private val wishes =
        Wishes(
            languages = listOf("de-CH", "en"),
            hasDescription = true,
            subtitles = SubtitleRules(languages = listOf("de"), always = true, prefersCaptions = true),
            maxHeight = 1080,
            maxBitrate = 5_000_000_000,
            allowsHdr = true,
            surface = 2400 to 1080,
            liveDistance = 3.5.seconds,
            history = 25,
            matchesFrameRate = true,
        )

    private val local =
        Opening(
            item = 4,
            address = "content://media/7",
            file = MediaFile(descriptor = 77, offset = 512, length = 4096),
            plays = true,
        )

    private val commands =
        mapOf(
            "open" to
                Command.Open(
                    Opening(
                        item = 3,
                        address = "https://example.com/ä.m3u8",
                        backups = listOf("https://example.org/a.m3u8"),
                        kind = Opening.Kind.Stream,
                        start = 90.seconds,
                        end = 150.seconds,
                        date = 1_800_000_000.seconds,
                        clientData = ClientData(content = "a", session = "b", inHeaders = true),
                        playsAds = true,
                        rate = 1.25,
                        scripts =
                            listOf(
                                Opening.Script("https://example.com/a.srt", "Kommentar", "de", isCaptions = true),
                                Opening.Script(""),
                            ),
                        wishes = wishes,
                    )
                ),
            "open-file" to Command.Open(local),
            "open-font" to Command.Open(local.copy(embeddedFonts = true, playsAds = true)),
            "prepare" to Command.Prepare(local),
            "prepare-nothing" to Command.Prepare(null),
            "follow" to Command.Follow(item = 3, number = 9),
            "close" to Command.Close,
            "play" to Command.Play,
            "pause" to Command.Pause,
            "seek" to Command.Seek(9, 12.345.seconds),
            "step" to Command.Step(9, isForward = true),
            "rate" to Command.SetRate(1.5),
            "select" to Command.Select(Lane.Picture, 2),
            "select-auto" to Command.Select(Lane.Sound, null),
            "subtitles" to Command.ShowSubtitles(SubtitleChoice.Track(1), second = 4, delay = (-250).milliseconds),
            "subtitles-off" to Command.ShowSubtitles(SubtitleChoice.Off),
            "subtitles-auto" to Command.ShowSubtitles(SubtitleChoice.Automatic),
            "repeat" to Command.SetRepeatedRange(1.seconds..12.345.seconds),
            "repeat-over" to Command.SetRepeatedRange(null),
            "sound-delay" to Command.SetAudioDelay((-120).milliseconds),
            "script" to
                Command.AddSubtitles(
                    Opening.Script("https://example.com/a.srt", "Kommentar", "de", isForced = false, isCaptions = true)
                ),
            "prefer" to Command.Prefer(wishes),
            "preview" to Command.Preview(11, 12.345.seconds, size = 512),
            "preview-over" to Command.Preview(11, null),
            "skip" to Command.SkipAd,
            "volume" to Command.SetVolume(0.5),
            "effects" to Command.SetEffects(AudioEffects(pitch = -2.5f, equalizer = listOf(6f, 0f, -12f))),
            "online" to Command.SetOnline(true),
            "rest" to Command.Rest,
            "responded" to
                Command.Responded(
                    item = 3,
                    id = 8,
                    Reply(
                        status = 206,
                        length = 5_000_000_000,
                        range = "bytes 0-1/2",
                        version = "\"x\"",
                        wait = 2.seconds,
                        address = "https://example.com/b",
                        station = "Radio",
                        interval = 16_000,
                        isNearby = true,
                    ),
                ),
            "finished" to Command.Finished(3, 8),
            "broke" to Command.Broke(3, 8, Command.Cause.Timeout),
        )

    private val fetch =
        News.Fetch(
            item = 3,
            id = 8,
            address = "https://example.com/a.mp4",
            range = null,
            isHeadOnly = false,
            reason = News.Fetch.Reason.Media,
            skipsCache = false,
            isAnonymous = false,
            patience = null,
            headers = emptyMap(),
        )

    private val news =
        mapOf(
            "fetch" to
                fetch.copy(
                    range = 5_000_000_000..5_000_000_099,
                    skipsCache = true,
                    patience = 8.seconds,
                    headers = mapOf("CMCD-Object" to "br=800"),
                ),
            "fetch-all" to fetch.copy(isHeadOnly = true, reason = News.Fetch.Reason.Service, isAnonymous = true),
            "fetch-script" to fetch.copy(address = "https://example.com/a.srt", reason = News.Fetch.Reason.Text),
            "cancel" to News.Cancel(3, 8),
            "status" to News.Status(3, 9, News.Status.Phase.Playing, 0),
            "status-reconnecting" to News.Status(3, 9, News.Status.Phase.Reconnecting, 2),
            "timeline" to News.Timeline(3, (-1).seconds, 1.minutes, isLive = true, distance = 6.seconds),
            "offer" to
                News.Offer(
                    3,
                    pictures =
                        listOf(
                            Quality(
                                label = "1080p",
                                mimeType = "video/mp4; codecs=\"hvc1\"",
                                language = null,
                                bitrate = 5_000_000_000,
                                size = 1920 to 1080,
                                frameRate = 23.976,
                                channels = null,
                                range = Quality.Range.Pq,
                                isDescription = false,
                            )
                        ),
                    sounds =
                        listOf(
                            Quality(
                                label = "Kommentar",
                                mimeType = null,
                                language = "de",
                                bitrate = 0,
                                size = null,
                                frameRate = null,
                                channels = 6,
                                range = Quality.Range.Sdr,
                                isDescription = true,
                                isMachineGenerated = true,
                            )
                        ),
                    subtitles =
                        listOf(
                            Subtitle(null, "en", "webvtt", isForced = true, isCaptions = false, service = null, isTranslation = true),
                            Subtitle("Kommentar", "de", "", isForced = false, isCaptions = true, service = null),
                        ),
                    missing =
                        listOf(
                            Quality(
                                label = null,
                                mimeType = "audio/mp4; codecs=\"dts\"",
                                language = "en",
                                bitrate = 0,
                                size = null,
                                frameRate = null,
                                channels = null,
                                range = Quality.Range.Sdr,
                                isDescription = false,
                            )
                        ),
                ),
            "chosen" to News.Chosen(3, Lane.Sound, 4),
            "cues" to
                News.Cues(
                    3,
                    listOf(
                        EngineCue(
                            start = 1.5.seconds,
                            end = Long.MAX_VALUE.nanoseconds,
                            text = "Hällo\nyou",
                            styles = listOf(EngineCue.Style(start = 0, end = 5, flags = 3)),
                            place =
                                EngineCue.Place(
                                    x = 0.5,
                                    y = 0.25,
                                    anchorX = 0.5,
                                    anchorY = 1.0,
                                    line = -2,
                                    size = null,
                                    align = 0.0,
                                    isPhysical = true,
                                    hasLogicalAnchor = false,
                                    direction = EngineCue.Direction.Right,
                                    region = EngineCue.Region(index = 1, lines = 3, scrollsUp = true),
                                ),
                            isSecond = false,
                        ),
                        EngineCue(0.seconds, 2.seconds, "a", styles = emptyList(), place = null, isSecond = true),
                    ),
                ),
            "cues-none" to News.Cues(3, emptyList()),
            "date" to News.Date(3, 1_800_000_000.seconds),
            "date-unknown" to News.Date(3, null),
            "range" to
                News.Range(
                    item = 3,
                    position = 12.345.seconds,
                    id = "ad-1",
                    kind = "com.example",
                    date = 1_800_000_000.seconds,
                    duration = 30.seconds,
                    attributes = "X-ID=\"1\"",
                ),
            "session-data" to
                News.Session(
                    3,
                    listOf(
                        SessionData("com.example.title", "de", "Nacht"),
                        SessionData("com.example.cast", uri = "https://example.com/cast.json", isJson = true),
                    ),
                ),
            "about" to
                News.About(
                    3,
                    tags = mapOf("title" to "Clip"),
                    chapters = listOf(News.About.Chapter(0.seconds, 1.5.seconds, "One")),
                ),
            "small-none" to News.Preview(3, 11, null),
            "ad" to News.Ad(3, News.Ad.Spot("a", 1, 3, duration = null, canSkip = true, offersSkip = false)),
            "ad-length" to News.Ad(3, News.Ad.Spot("a", 1, 3, 30.seconds, canSkip = true, offersSkip = false)),
            "ad-over" to News.Ad(3, null),
            "lost" to News.Lost(3, Problem(Problem.Kind.Network)),
            "failed" to News.Failed(3, 9, Problem(Problem.Kind.Http, status = 503, wait = 30.seconds)),
            "failed-unsupported" to
                News.Failed(3, 9, Problem(Problem.Kind.Decoder, details = listOf("video/x", "video/y"))),
            "declined" to
                News.Declined(3, 9, "a codec", missing = listOf("video/x", "audio/y"), needsFfmpeg = true),
            "subtitles-on" to News.SubtitlesOn(3, 1),
            "subtitles-none" to News.SubtitlesOn(3, null),
            "ready" to News.Ready(3, 9),
            "begun" to News.Begun(3, 40.milliseconds),
            "followed" to News.Followed(3, number = 9, next = 8),
            "useless" to News.Useless(3, 1, Problem(Problem.Kind.Http, status = 404)),
            "picture" to News.PictureSize(3, 1920, 804),
            "decoder" to News.Decoder(3, Lane.Sound, "c2.android.avc.decoder"),
            "recovered" to News.Recovered(3, "c2.android.avc.decoder", "-10000"),
            "mute" to News.Mute(3, "dts"),
            "broken" to News.Broken(3, "c2.android.avc.decoder", "-10000"),
            "mistake" to News.Mistake(3, "a"),
        )

    /** Classes that hold images do not compare them, because nobody needs that. */
    private val images =
        mapOf<String, (News) -> Unit>(
            "message" to
                {
                    val message = assertIs<News.Message>(it)
                    assertEquals(listOf(12.345.seconds, 30.seconds), listOf(message.position, message.duration))
                    assertEquals(listOf("urn:scte:scte35:2014:xml+bin", "1"), listOf(message.scheme, message.value))
                    assertEquals(0xFFFFFFFF, message.id)
                    assertContentEquals(byteArrayOf(0xFC.toByte(), 0x30), message.data)
                    assertNull(message.title)
                },
            "cover" to { assertContentEquals(byteArrayOf(1, 2, 3), assertIs<News.Cover>(it).image) },
            "font" to
                {
                    val font = assertIs<News.Font>(it)
                    assertEquals("Page", font.family)
                    assertEquals(54, font.bytes.size)
                    assertEquals("OTTO", font.bytes.decodeToString(0, 4))
                    assertEquals("Page", font.bytes.copyOfRange(46, 54).toString(Charsets.UTF_16BE))
                },
            "font-damaged" to
                {
                    val font = assertIs<News.Font>(it)
                    assertEquals("", font.family)
                    assertContentEquals(byteArrayOf(), font.bytes)
                },
            "cues-png-text" to
                {
                    val cues = assertIs<News.Cues>(it).cues
                    assertEquals(listOf(false, true), cues.map { cue -> cue.isSecond })
                    val image = assertNotNull(cues.first().picture)
                    assertNull(image.pixels)
                    assertEquals(listOf(0.25, 0.5, 0.25, 0.25), listOf(image.left, image.top, image.width, image.height))
                    val png = assertNotNull(image.png)
                    assertEquals(70, png.size)
                    assertEquals("PNG", png.decodeToString(1, 4))
                    assertEquals("IEND", png.decodeToString(62, 66))
                    assertEquals("One two", cues.last().text)
                    val line = EngineCue.Style(0, 7, 1, 0x7fffffff, "Page")
                    val word = EngineCue.Style(4, 7, 0, 0x7f123456)
                    assertEquals(listOf(line, word), cues.last().styles)
                    assertEquals(EngineCue.Appearance(20f / 288, null, null), cues.last().appearance)
                },
            "cues-karaoke" to
                {
                    val cue = assertIs<News.Cues>(it).cues.single()
                    assertEquals("Hi", cue.text)
                    assertTrue(cue.isSecond)
                    val outline = EngineCue.Edge(0.02f, 0xff000000.toInt())
                    val shadow = EngineCue.Edge(0.03f, 0xff00ff00.toInt())
                    val part = EngineCue.Syllable(0, 2, 0.5f, 0xffff0000.toInt(), true)
                    val style = EngineCue.Appearance(0.2f, outline, shadow, 0.5f, 1.25f, 0.9f, 12f, listOf(part))
                    assertEquals(style, cue.appearance)
                },
            "cues-drawn" to
                {
                    val cue = assertIs<News.Cues>(it).cues.single()
                    assertEquals(listOf("", false), listOf(cue.text, cue.isSecond))
                    val picture = assertNotNull(cue.picture)
                    assertEquals(1, picture.number)
                    assertEquals(listOf(192.0 / 1920, 900.0 / 1080), listOf(picture.left, picture.top))
                    assertEquals(listOf(3.0 / 1920, 1.0 / 1080), listOf(picture.width, picture.height))
                    val pixels = assertNotNull(picture.pixels)
                    assertEquals(listOf(3, 1), listOf(pixels.width, pixels.height))
                    assertContentEquals(ByteArray(12) { -128 }, pixels.pixels)
                },
            "cues-drawn-more" to
                {
                    val pictures = assertIs<News.Cues>(it).cues.map { cue -> assertNotNull(cue.picture) }
                    assertEquals(listOf(1 to null, 2 to 4), pictures.map { one -> one.number to one.pixels?.width })
                },
            "small-image" to
                {
                    val cell = assertIs<News.Preview.Cell>(assertIs<News.Preview>(it).picture)
                    assertEquals(listOf(1, 2, 10, 20), listOf(cell.column, cell.row, cell.columns, cell.rows))
                    assertContentEquals(byteArrayOf(4, 5), cell.image)
                },
            "small-pixels" to
                {
                    val pixels = assertIs<News.Preview.Pixels>(assertIs<News.Preview>(it).picture)
                    assertEquals(listOf(2, 1), listOf(pixels.width, pixels.height))
                    assertContentEquals(byteArrayOf(1, 2, 3, -1, 4, 5, 6, -1), pixels.pixels)
                },
        )
}
