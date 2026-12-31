package com.xvpfoundation.xvp

import android.graphics.Color
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.abs
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import mockwebserver3.MockResponse
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** Files with subtitles that a viewer brings from anywhere. Whatever is in them, the film goes on. */
@RunWith(AndroidJUnit4::class)
class SubtitleFilesTest {

    private val stage = StageRule()

    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(stage)

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val events = CopyOnWriteArrayList<PlayerEvent>()
    private val player = XvpPlayer(instrumentation.targetContext, onEvent = events::add)
    private val requests = ConcurrentHashMap<String, AtomicInteger>()
    private val words = "1\n00:00:00,000 --> 00:01:00,000\nHallo\n\n"

    private val server = RawServer {
        requests.getOrPut(path.drop(1)) { AtomicInteger() }.incrementAndGet()
        fun answer(body: ByteArray) {
            begin("200 OK", "Content-Length: ${body.size}")
            say(body)
        }
        when (path) {
            "/good.srt" -> answer(words.encodeToByteArray())
            "/sign.ttml" -> answer(sign.encodeToByteArray())
            "/Readings.ttml", "/Timed.ttml", "/Comments.vtt" ->
                answer(instrumentation.context.assets.open(path.drop(1)).use { it.readBytes() })
            "/captions.mp4" -> answer(withCaptions())
            "/long.mp4" -> answer(slowCaptions(16))
            "/silent.mp4" -> answer(slowCaptions(32))
            "/moving.ass" -> answer(moving.encodeToByteArray())
            // Some Android versions ship a variable Roboto larger than the 2 MiB attachment limit.
            "/fonts.mkv" -> answer(withFont(File("/system/fonts/NotoSerif-Regular.ttf").readBytes()))
            "/damaged.mkv" -> answer(withFont(ByteArray(4096)))
            "/disc.sup" -> answer(disc)
            "/slow.srt" -> {
                Thread.sleep(1500)
                answer(words.encodeToByteArray())
            }
            "/empty.srt" -> answer(ByteArray(0))
            "/page.srt" -> answer("<!doctype html><title>Please sign in</title>".encodeToByteArray())
            "/film.srt" -> answer(instrumentation.context.assets.open("Clip.mp4").use { it.readBytes() })
            "/huge.srt" -> {
                begin("200 OK")
                val part = words.repeat(1000).encodeToByteArray()
                while (true) say(part) // until nobody listens
            }
            "/silent.srt" -> Thread.sleep(60_000)
            "/busy.srt" -> begin("503 Service Unavailable", "Content-Length: 0")
            else -> begin("404 Not Found", "Content-Length: 0")
        }
    }

    @AfterTest
    fun close(): Unit = runBlocking {
        player.close()
        player.awaitClosed()
        server.close()
    }

    private fun count(name: String): Int = requests[name]?.get() ?: 0

    private fun file(name: String) = SubtitleFile(server.at(name), label = name)

    @Test
    fun rubyKeepsTheAuthorsBrackets(): Unit = runBlocking {
        val _ = stage.show(player)
        player.open(Media("file:///android_asset/Clip.mp4", start = 1.seconds))
        withTimeout(10.seconds) {
            player.state.first { it.isReady }
            player.addSubtitles(file("Readings.ttml"))
            val cue = player.cues.first { it.isNotEmpty() }.single()
            assertEquals("🌅日【ひ】月(つき)", cue.text)
        }
    }

    @Test
    fun timedSubtitlesAcrossSeeks(): Unit = runBlocking {
        val _ = stage.show(player)
        player.open(Media("file:///android_asset/Clip.mp4", start = 0.5.seconds))
        withTimeout(10.seconds) {
            player.state.first { it.isReady }
            player.addSubtitles(file("Timed.ttml"))
            player.cues.first { it.singleOrNull()?.text == "Seen" }
            player.seekTo(1.5.seconds)
            player.cues.first { it.isEmpty() }
            player.seekTo(2.5.seconds)
            player.cues.first { it.singleOrNull()?.text == "Seen" }
            player.addSubtitles(file("Comments.vtt"))
            player.seekTo(1.5.seconds)
            player.cues.first { it.singleOrNull()?.text == "Two" }
            player.seekTo(0.5.seconds)
            player.cues.first { it.singleOrNull()?.text == "One" }
        }
        assertNull(player.state.value.error)
    }

    // A red pixel with a position, as the film sends it.
    private val sign =
        """<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling" s:extent="4px 4px">
            <head><layout><region xml:id="r" s:origin="1px 2px" s:extent="1px 1px"/></layout></head>
            <body><div region="r" begin="1s" end="3s"><image type="image/png" s:extent="1px 1px"
            src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg=="/></div></body></tt>"""

    @Test
    fun aPngInATtmlFileGoesWhereTheSignBelongs(): Unit = runBlocking {
        val _ = stage.show(player)
        player.open(Media("file:///android_asset/Clip.mp4", start = 2.seconds))
        withTimeout(10.seconds) {
            player.state.first { it.isReady }
            player.addSubtitles(file("sign.ttml"))
            val cue = player.cues.first { it.isNotEmpty() }.single()
            assertEquals(Color.RED, cue.image?.getPixel(1, 2))
            assertEquals(Color.TRANSPARENT, cue.image?.getPixel(0, 0))
            player.seekTo(3.5.seconds)
            player.cues.first { it.isEmpty() }
        }
        assertNull(player.state.value.error)
    }

    // A white bar from one second to three, followed by a clear.
    private val disc =
        (
            "504700015f900000000016001300800048100001800000010000000000300037504700015f9000" +
            "000000140007000001eb8080ff504700015f9000000000150010000000c00000090020000100a0" +
            "010000504700015f9000000000800000504700041eb00000000016000b00800048100001800000" +
            "00504700041eb000000000800000"
        ).hexToByteArray()

    @Test
    fun aPngCanStayBesideTheEmbeddedTextUntilItExpires(): Unit = runBlocking {
        val _ = stage.show(player)
        player.open(Media("file:///android_asset/Bilingual.mp4", start = 1.5.seconds))
        withTimeout(10.seconds) {
            val tracks = player.state.first { it.isReady }.tracks
            player.selectSubtitles(tracks.subtitles.first { it.language == "en" })
            player.addSubtitles(file("sign.ttml"), select = false)
            player.state.first { it.tracks.subtitles.any { track -> track.label == "sign.ttml" } }
            player.selectSecondSubtitles(player.availableSecondSubtitles().single { it.label == "sign.ttml" })
            repeat(5) {
                val pair = player.cues.first { cues -> cues.size == 2 && cues.first().text == "One" }
                assertTrue(pair.last().isSecond)
                assertEquals(Color.RED, pair.last().image?.getPixel(1, 2))
                player.seekTo(3.5.seconds)
                player.cues.first { it.singleOrNull()?.text == "Two" }
                player.seekTo(1.5.seconds)
            }
        }
        assertEquals(1, count("sign.ttml"))
        assertNull(player.state.value.error)
    }

    @Test
    fun twoStreamingPlaylistsKeepTheirLanguagesAcrossSeeks(): Unit = runBlocking {
        val _ = stage.show(player)
        fun text(file: String) = instrumentation.context.assets.open("stream/$file").bufferedReader().use { it.readText() }
        val hls = text("master.m3u8")
        val words = hls.lineSequence().first { "TYPE=SUBTITLES" in it }
        val german = words.replace("English", "Deutsch").replace("\"en\"", "\"de\"").replace("words.m3u8", "texte.m3u8")
        val dash = text("manifest.mpd")
        val english = dash.substring(dash.indexOf("<AdaptationSet contentType=\"text\"")).substringBefore("</AdaptationSet>")
        val translated = english.replace("\"en\"", "\"de\"").replace("words", "texte")
        val files =
            mapOf(
                "master.m3u8" to hls.replace(words, "$words\n$german"),
                "manifest.mpd" to dash.replace(english, "$english</AdaptationSet>\n$translated"),
                "texte.m3u8" to text("words.m3u8").replace("words.vtt", "texte.vtt"),
                "texte.vtt" to text("words.vtt").replace("Two birds at sea", "Zwei Vögel").replace("It is warm", "Warm"),
            )
        MediaServer().use { source ->
            source.trouble = { request -> files[request.name]?.let { MockResponse.Builder().body(it).build() } }
            for (name in listOf("master.m3u8", "manifest.mpd")) {
                val film = Media(source.at("stream/$name"), start = 1.seconds)
                val loads = source.count("texte.vtt")
                player.open(film)
                withTimeout(20.seconds) {
                    val tracks = player.state.first { it.media == film && it.isReady }.tracks.subtitles
                    val first = tracks.single { it.language == "en" }
                    player.selectSubtitles(first)
                    player.cues.first { it.singleOrNull()?.text == "Two birds at sea" }
                    assertEquals(loads, source.count("texte.vtt"))
                    player.selectSecondSubtitles(player.availableSecondSubtitles().single { it.language == "de" })
                    repeat(4) {
                        player.cues.first { cues -> cues.map { it.text } == listOf("Two birds at sea", "Zwei Vögel") }
                        player.seekTo(9.seconds)
                        val pair = player.cues.first { cues -> cues.map { it.text } == listOf("It is warm", "Warm") }
                        assertEquals(listOf(false, true), pair.map { it.isSecond })
                        player.seekTo(1.seconds)
                    }
                    player.selectSecondSubtitles(null)
                    player.cues.first { it.singleOrNull()?.text == "Two birds at sea" }
                }
                assertNull(player.state.value.error)
            }
        }
    }

    @Test
    fun twoLanguagesStayTogetherAcrossSeeksAndTrackChanges(): Unit = runBlocking {
        val _ = stage.show(player)
        for (format in listOf("mkv", "mp4")) {
            val film = Media("file:///android_asset/Bilingual.$format")
            player.open(film)
            withTimeout(30.seconds) {
                val tracks = player.state.first { it.media == film && it.isReady }.tracks.subtitles
                assertEquals(2, tracks.size)
                player.selectSubtitles(tracks[0])
                player.selectSecondSubtitles(tracks[1])
                repeat(10) {
                    player.cues.first { cues -> cues.map { it.text } == listOf("One", "Eins") }
                    player.seekTo(3.5.seconds)
                    val pair = player.cues.first { cues -> cues.map { it.text } == listOf("Two", "Zwei") }
                    assertEquals(listOf(false, true), pair.map { it.isSecond })
                    player.selectSecondSubtitles(null)
                    player.cues.first { cues -> cues.singleOrNull()?.text == "Two" }
                    player.selectSecondSubtitles(tracks[1])
                    player.seekTo(1.seconds)
                }
                player.cues.first { cues -> cues.map { it.text } == listOf("One", "Eins") }
                player.setSubtitleDelay((-2.5).seconds)
                player.cues.first { cues -> cues.map { it.text } == listOf("Two", "Zwei") }
                player.setSubtitleDelay(2.seconds)
                player.cues.first { it.isEmpty() }
                player.setSubtitleDelay(0.seconds)
                player.selectSubtitles(tracks[1])
                player.cues.first { it.singleOrNull()?.text == "Eins" }
                player.selectSecondSubtitles(tracks[0])
                player.cues.first { cues -> cues.map { it.text } == listOf("Eins", "One") }
                player.addSubtitles(file("good.srt"))
                player.cues.first { cues -> cues.map { it.text } == listOf("Hallo", "One") }
                player.selectSubtitles(null)
                player.cues.first { it.isEmpty() }
            }
            assertNull(player.state.value.error)
        }
    }

    /** Add two A/53 triplets to the first AVC SEI message. Shorten the encoder label to keep every offset. */
    private fun withCaptions(): ByteArray {
        val movie = instrumentation.context.assets.open("Bilingual.mp4").use { it.readBytes() }
        val at = 3096
        val label = movie.copyOfRange(at, at + 20)
        check(label.copyOf(4).contentEquals("05ffff6b".hexToByteArray()))
        val caption = "0411b50031474139340342fffc9429fcc8e9ff".hexToByteArray()
        label[3] = (label[3] - caption.size).toByte()
        caption.copyInto(movie, at)
        label.copyInto(movie, at + caption.size)
        return movie
    }

    // Slow the five-second film down. The keyframes were one second apart.
    private fun slowCaptions(factor: Int): ByteArray {
        val movie = ByteBuffer.wrap(withCaptions())
        for (box in listOf(44, 296, 2061, 2593)) {
            val scale = box + 16
            check(movie.getInt(scale) == if (box == 296) 16_000 else 1_000_000)
            movie.putInt(scale, movie.getInt(scale) / factor)
        }
        return movie.array()
    }

    @Test
    fun enablingCaptionsAfterALongSilentSeekKeepsThePausedPicture(): Unit = runBlocking {
        val output = stage.show(player)
        player.open(Media(server.at("silent.mp4"), start = 1.seconds))
        withTimeout(20.seconds) {
            val tracks = player.state.first { it.tracks.subtitles.any { track -> track.isCaptions } }.tracks
            val caption = tracks.subtitles.single { it.isCaptions }
            player.selectSubtitles(null)
            player.seekTo(127.seconds)
            assertTrue(player.awaitReady())
            output.hasPicture.first { it }
            assertNull(player.state.value.tracks.currentSubtitles)
            assertNull(player.state.value.tracks.secondSubtitles)
            assertTrue(player.cues.value.isEmpty())
            val shown = player.statistics().shownPictures
            player.selectSubtitles(caption)
            player.cues.first { it.singleOrNull()?.text == "Hi" }
            assertEquals(127.seconds, player.position())
            assertEquals(shown, player.statistics().shownPictures)
        }
        assertNull(player.state.value.error)
    }

    @Test
    fun aCaptionThatBeganBeforeThePreviousKeyframeSurvivesALongSeek(): Unit = runBlocking {
        val _ = stage.show(player)
        player.open(Media(server.at("long.mp4"), start = 1.seconds))
        withTimeout(20.seconds) {
            val tracks = player.state.first { it.tracks.subtitles.any { track -> track.isCaptions } }.tracks
            player.selectSubtitles(tracks.subtitles.first { it.language == "en" && !it.isCaptions })
            player.selectSecondSubtitles(player.availableSecondSubtitles().single { it.isCaptions })
            repeat(3) {
                player.cues.first { cues -> cues.map { it.text } == listOf("One", "Hi") }
                player.seekTo(53.seconds)
                player.cues.first { cues -> cues.map { it.text } == listOf("Two", "Hi") }
                player.seekTo(1.seconds)
            }
        }
        assertNull(player.state.value.error)
    }

    @Test
    fun aCaptionFoundInTheVideoCanJoinTheFirstLanguage(): Unit = runBlocking {
        val _ = stage.show(player)
        player.open(Media(server.at("captions.mp4"), start = 0.5.seconds))
        withTimeout(10.seconds) {
            val tracks = player.state.first { it.tracks.subtitles.any { track -> track.isCaptions } }.tracks
            player.selectSubtitles(tracks.subtitles.first { it.language == "en" && !it.isCaptions })
            val caption = player.availableSecondSubtitles().single { it.isCaptions }
            assertEquals("application/cea-608", caption.mimeType)
            player.selectSecondSubtitles(caption)
            player.cues.first { cues -> cues.map { it.text } == listOf("One", "Hi") }
        }
        assertNull(player.state.value.error)
    }

    @Test
    fun aQuickTimeCaptionAppearsAndClearsBesideAnotherLanguage() =
        captionBesideWords("Line21.mp4", "application/cea-608")

    @Test
    fun aTeletextPageAppearsAndClearsBesideAnotherLanguage() = captionBesideWords("Teletext.ts", "application/teletext")

    private fun captionBesideWords(name: String, type: String): Unit = runBlocking {
        val _ = stage.show(player)
        player.open(Media("file:///android_asset/$name", start = 1.seconds))
        withTimeout(10.seconds) {
            player.state.first { it.isReady }
            player.addSubtitles(file("good.srt"))
            awaitWords()
            val caption = player.availableSecondSubtitles().single()
            assertEquals(type, caption.mimeType)
            if (name == "Line21.mp4") assertTrue(caption.isCaptions)
            player.selectSecondSubtitles(caption)
            player.cues.first { cues -> cues.map { it.text } == listOf("Hallo", "Hi") }
            player.selectSubtitles(caption)
            player.cues.first { it.singleOrNull()?.text == "Hi" }
            assertNull(player.state.value.tracks.secondSubtitles)
            player.seekTo(2.5.seconds)
            player.cues.first { it.isEmpty() }
            player.seekTo(1.seconds)
            player.cues.first { it.singleOrNull()?.text == "Hi" }
        }
        assertNull(player.state.value.error)
    }

    @Test
    fun bothAssTracksFollowTheClockWhilePlayingAndSeeking(): Unit = runBlocking {
        val _ = stage.show(player)
        player.open(
            Media("file:///android_asset/karaoke.mkv", start = 0.3.seconds, subtitles = listOf(file("moving.ass")))
        )
        withTimeout(15.seconds) {
            val tracks = player.state.first { it.isReady }.tracks
            player.selectSubtitles(tracks.subtitles.first())
            player.selectSecondSubtitles(player.availableSecondSubtitles().single())
            fun Cue.progress() = checkNotNull(appearance).karaoke.single().progress
            suspend fun at(progress: Float) {
                val cues = player.cues.first { it.size == 2 && abs(it.first().progress() - progress) < 0.015f }
                assertTrue(
                    abs(cues.last().progress() - progress) < 0.015f,
                    "expected $progress, got ${cues.map { it.progress() }}",
                )
                assertTrue(abs(checkNotNull(cues.last().placement).x - (0.1f + 0.8f * progress)) < 0.015f)
            }
            at(0.1f)
            player.play()
            player.cues.first { it.size == 2 && it.first().progress() > 0.2f }
            player.pause()
            player.seekTo(2.4.seconds)
            at(0.8f)
            player.setSubtitleDelay(0.9.seconds)
            at(0.5f)
            player.seekTo(1.2.seconds)
            at(0.1f)
        }
        assertNull(player.state.value.error)
    }

    private val moving =
        """[Script Info]
PlayResX: 200
PlayResY: 100
[V4+ Styles]
Format: Name, Fontsize
Style: Main,20
[Events]
Dialogue: 0,0:00:00.00,0:00:03.00,Main,,0,0,0,,{\move(20,50,180,50)\kf300}Hi
"""

    @Test
    fun aFilmCanStyleItsOwnWords(): Unit = runBlocking {
        val _ = stage.show(player)
        player.open(Media("file:///android_asset/ass.mkv", start = 1.seconds))
        withTimeout(10.seconds) {
            val tracks = player.state.first { it.tracks.subtitles.isNotEmpty() }.tracks
            player.selectSubtitles(tracks.subtitles.single())
            val cues = player.cues.first { it.size == 2 }
            val yellow = cues.single { it.text == "Yellow" }
            assertTrue(yellow.styles.any { it.isBold && it.color == Color.YELLOW })
            assertTrue(cues.single { it.text == "Italic" }.styles.any { it.isItalic })
        }
    }

    /** Give ass.mkv a font of the test device. Replace its seek head and padding with an attachment. */
    private fun withFont(font: ByteArray): ByteArray {
        val film = instrumentation.context.assets.open("ass.mkv").use { it.readBytes() }
        val name = "Style: Default,Helvetica".encodeToByteArray()
        val at = film.indices.first { film[it] == name[0] && film.copyOfRange(it, it + name.size).contentEquals(name) }
        "Style:Default,Noto Serif".encodeToByteArray().copyInto(film, at)
        fun element(id: String, data: ByteArray) =
            id.hexToByteArray() + ByteBuffer.allocate(4).putInt(0x10000000 or data.size).array() + data
        val file =
            element("466e", "NotoSerif.ttf".encodeToByteArray()) +
                element("4660", "font/ttf".encodeToByteArray()) +
                element("46ae", byteArrayOf(1)) +
                element("465c", font)
        val attachments = element("1941a469", element("61a7", file))
        return film.copyOf(44) + "01ffffffffffffff".hexToByteArray() + attachments + film.copyOfRange(213, film.size)
    }

    @Test
    fun onlyTrustedFilmsCanBringTheirOwnFonts(): Unit = runBlocking {
        val _ = stage.show(player)
        for ((name, trust) in listOf("fonts.mkv" to false, "fonts.mkv" to true, "damaged.mkv" to true)) {
            player.open(Media(server.at(name), id = "$name-$trust", start = 1.seconds, embeddedFonts = trust))
            withTimeout(10.seconds) {
                val tracks = player.state.first { it.isReady || it.error != null }.tracks
                assertNull(player.state.value.error)
                player.selectSubtitles(tracks.subtitles.single())
                val expected = trust && name == "fonts.mkv"
                val styled = player.cues.first { cues ->
                    cues.size == 2 && cues.flatMap { it.styles }.all { (it.typeface != null) == expected }
                }
                assertTrue(styled.all { cue -> cue.styles.any { it.isBold } })
                player.addSubtitles(file("good.srt"))
                awaitWords()
                player.selectSecondSubtitles(tracks.subtitles.single())
                val both = player.cues.first { cues -> cues.size == 3 && cues.first().text == "Hallo" }
                assertTrue(both.first().styles.isEmpty())
                assertEquals(styled.map { it.styles }, both.filter { it.isSecond }.map { it.styles })
            }
            assertNull(player.state.value.error)
        }
    }

    @Test
    fun aDiscFileFollowsThePausedPlayhead(): Unit = runBlocking {
        val _ = stage.show(player)
        player.open(Media("file:///android_asset/Clip.mp4", start = 2.seconds))
        withTimeout(10.seconds) { player.state.first { it.isReady } }
        player.addSubtitles(file("disc.sup"))
        withTimeout(10.seconds) {
            repeat(10) {
                val cue = player.cues.first { it.isNotEmpty() }.single()
                assertEquals(32, cue.picture?.bitmap?.width)
                player.setSubtitleDelay(2.seconds)
                player.cues.first { it.isEmpty() }
                player.setSubtitleDelay(Duration.ZERO)
                player.cues.first { it.isNotEmpty() }
                player.seekTo(4.seconds)
                player.cues.first { it.isEmpty() }
                player.seekTo(2.seconds)
            }
        }
        assertEquals(1, count("disc.sup"))
        assertTrue(failures("disc.sup").isEmpty())
    }

    private fun failures(name: String): List<XvpException> =
        events.filterIsInstance<PlayerEvent.SubtitlesFailed>().filter { it.file.label == name }.map { it.error }

    private suspend fun awaitWords(patience: Duration = 5.seconds): Unit = withTimeout(patience) {
        val _ = player.cues.first { cues -> cues.any { it.text == "Hallo" } }
    }

    @Test
    fun aFilmGoesOnWhateverIsInAFile(): Unit = runBlocking {
        val _ = stage.show(player)
        player.play(Media("file:///android_asset/stream/master.m3u8"))
        player.setRepeatedRange(1.seconds..10.seconds) // it does not end meanwhile
        withTimeout(10.seconds) { val _ = player.state.first { it.isPlaying } }
        val useless =
            mapOf(
                "empty.srt" to XvpException.Damaged::class,
                "page.srt" to XvpException.Damaged::class,
                "film.srt" to XvpException.Damaged::class,
                "huge.srt" to XvpException.Damaged::class,
                "busy.srt" to XvpException.Http::class,
                "missing.srt" to XvpException.Http::class,
            )
        for ((name, kind) in useless) {
            player.addSubtitles(file(name))
            // Trouble passes, so a server with trouble is asked again for 15 s.
            withTimeout(25.seconds) { while (failures(name).isEmpty()) delay(10.milliseconds) }
            Log.i("XVPTest", "$name: ${failures(name)}")
            assertEquals(kind, failures(name).single()::class, name)
            // The menu does not say that it is on. Those of the stream take its place.
            withTimeout(2.seconds) { val _ = player.state.first { it.tracks.currentSubtitles?.label != name } }
        }
        assertEquals(5 to 1, count("busy.srt") to count("missing.srt"))
        // Nobody has to wait for a server that says nothing.
        player.addSubtitles(file("silent.srt"))
        delay(1.seconds)
        assertEquals("silent.srt", player.state.value.tracks.currentSubtitles?.label)
        // Nobody loads what nobody has chosen.
        player.addSubtitles(file("slow.srt"), select = false)
        delay(500.milliseconds)
        assertEquals(1 to 0, count("silent.srt") to count("slow.srt"))
        player.selectSubtitles(player.state.value.tracks.subtitles.first { it.label == "slow.srt" })
        awaitWords()
        // The same one twice is one, and it is on at once.
        player.selectSubtitles(null)
        player.addSubtitles(file("slow.srt"))
        awaitWords()
        assertEquals(1, player.state.value.tracks.subtitles.count { it.label == "slow.srt" })
        assertEquals(1, count("slow.srt"))
        delay(1.seconds)
        for (name in useless.keys) assertEquals(1, failures(name).size, name)
        assertEquals(useless.size, events.count { it is PlayerEvent.SubtitlesFailed })
        assertEquals(1, events.count { it is PlayerEvent.Started })
        // The decoder of an emulator can fail and give way to another one, which is no concern of this test.
        assertTrue(events.none { it is PlayerEvent.Finished }, "$events")
        val recovered = events.filterIsInstance<PlayerEvent.Recovered>()
        assertTrue(recovered.all { it.error is XvpException.Output }, "$recovered")
        assertTrue(player.state.value.isPlaying, "${player.state.value}")
        assertEquals(0, player.statistics().stallCount)
    }

    @Test
    fun aFileCanComeAtTheWorstMoment(): Unit = runBlocking {
        val _ = stage.show(player)
        val film = Media("file:///android_asset/stream/master.m3u8")
        // Before anybody knows the film, and the app opens it once more at once.
        player.play(film)
        player.addSubtitles(file("good.srt"))
        player.play(film)
        player.updateQueue { queue -> queue.items.map { it.copy(title = "The film") } }
        awaitWords()
        assertEquals(listOf("good.srt"), player.state.value.media?.subtitles?.map { it.label })
        // A moment before the end.
        player.seekTo(11.6.seconds)
        withTimeout(10.seconds) { while (player.position() < 11.8.seconds) delay(5.milliseconds) }
        player.addSubtitles(file("slow.srt"))
        withTimeout(10.seconds) { val _ = player.state.first { it.status == PlaybackStatus.Ended } }
        // And behind it.
        player.addSubtitles(file("missing.srt"), select = false)
        delay(300.milliseconds)
        assertEquals(PlaybackStatus.Ended, player.state.value.status)
        player.seekTo(2.seconds)
        awaitWords()
        assertEquals("slow.srt", player.state.value.tracks.currentSubtitles?.label)
        val names = listOf("good.srt", "slow.srt", "missing.srt")
        assertEquals(names, player.state.value.tracks.subtitles.mapNotNull { it.label }.takeLast(3))
        assertTrue(events.none { it is PlayerEvent.SubtitlesFailed }, "$events")
        assertNull(player.state.value.error)
        // Nothing of it is in the next film.
        player.play(Media("file:///android_asset/Clip.mp4"))
        withTimeout(10.seconds) { val _ = player.state.first { it.isPlaying && it.media?.uri?.endsWith("Clip.mp4") == true } }
        assertEquals(emptyList(), player.state.value.tracks.subtitles)
        assertEquals(emptyList(), player.cues.value)
    }
}
