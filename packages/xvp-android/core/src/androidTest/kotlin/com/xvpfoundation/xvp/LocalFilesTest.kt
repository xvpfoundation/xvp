package com.xvpfoundation.xvp

import android.net.Uri
import android.util.Base64
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.reflect.KClass
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

/** Media on this device, wherever it is. */
@RunWith(AndroidJUnit4::class)
class LocalFilesTest {

    /** Without a screen of the app nobody would see it, and nothing would play. */
    @get:Rule val rules: RuleChain = RuleChain.outerRule(StrictRule()).around(StageRule())

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val player = TestPlayer()

    @AfterTest
    fun close(): Unit = runBlocking {
        player.close()
        player.engine.awaitClosed()
    }

    private suspend fun assertPlays(uri: String, length: Int = 4) {
        player.open(Media(uri, start = 1.seconds))
        player.awaitReady()
        assertEquals(length, player.now.timeline?.end?.inWholeSeconds?.toInt(), uri.take(60))
        player.awaitPhase(News.Status.Phase.Playing)
        player.awaitReady(player.seek(length.seconds - 1.seconds))
        player.awaitPhase(News.Status.Phase.Ended)
    }

    @Test
    fun filesPlay(): Unit = runBlocking {
        val file = File(context.cacheDir, "Clip & more.mp4")
        instrumentation.context.assets.open("Clip.mp4").use { from -> file.outputStream().use(from::copyTo) }
        assertPlays(file.path)
        assertPlays(Uri.fromFile(file).toString())
        assertPlays("data:video/mp4;base64," + Base64.encodeToString(file.readBytes(), Base64.DEFAULT))
    }

    @Test
    fun whatIsInTheAppPlays(): Unit = runBlocking {
        assertPlays("file:///android_asset/Clip.mp4")
        assertPlays("file:///android_asset/stream/master.m3u8", length = 12)
        assertPlays("android.resource://${instrumentation.context.packageName}/raw/small")
    }

    @Test
    fun whatOtherAppsSharePlays(): Unit = runBlocking {
        assertPlays("${ClipProvider.ADDRESS}/file")
        assertPlays("${ClipProvider.ADDRESS}/pipe")
    }

    @Test
    fun whatCannotBeReadSaysWhy(): Unit = runBlocking {
        val text = File(context.cacheDir, "words.txt").apply { writeText("These are only words. ".repeat(100)) }
        val nothing = File(context.cacheDir, "nothing.mp4").apply { writeText("") }
        val app = instrumentation.context.packageName
        val errors =
            mapOf(
                "${ClipProvider.ADDRESS}/secret" to XvpException.Blocked::class,
                "${ClipProvider.ADDRESS}/broken" to XvpException.Storage::class,
                "${ClipProvider.ADDRESS}/missing" to XvpException.Storage::class,
                "content://nobody.at.all/film" to XvpException.Storage::class,
                "file:///android_asset/missing.mp4" to XvpException.Storage::class,
                "android.resource://$app/raw/missing" to XvpException.Storage::class,
                "android.resource://nobody.at.all/raw/missing" to XvpException.Storage::class,
                "${context.cacheDir}/missing.mp4" to XvpException.Storage::class,
                "/data/system/packages.xml" to XvpException.Blocked::class,
                context.cacheDir.path to XvpException.Storage::class, // a folder
                text.path to XvpException.Unsupported::class,
                nothing.path to XvpException.Damaged::class,
                "data:video/mp4;base64,=!" to XvpException.Damaged::class,
            )
        val found = errors.keys.associateWith { address ->
            player.open(address)
            val error = player.awaitPhase(News.Status.Phase.Failed).failure
            checkNotNull(error)::class
        }
        assertEquals<Map<String, KClass<*>>>(errors, found)
    }

    /** An app that asks why wants more than "unsupported", and nobody wants an address in a log. */
    @Test
    fun theLogSaysWhyNothingPlays(): Unit = runBlocking {
        val lines = CopyOnWriteArrayList<String>()
        val before = Xvp.logger
        Xvp.setLogger { level, message, cause ->
            if (level == LogLevel.Warning) lines += message
            before.log(level, message, cause)
        }
        try {
            val text = File(context.cacheDir, "secret name.txt").apply { writeText("These are only words. ".repeat(100)) }
            player.open(text.path)
            assertIs<XvpException.Unsupported>(player.awaitPhase(News.Status.Phase.Failed).failure)
            Log.i("XVPTest", "The log says: $lines")
            assertTrue(lines.single().startsWith("Nothing here plays this: "), "$lines")
            assertFalse("secret" in lines.single(), "$lines")
        } finally {
            Xvp.setLogger(before)
        }
    }

    @Test
    fun aFileThatIsStillOnItsWayCanBeGivenUp(): Unit = runBlocking {
        for (close in listOf(false, true)) {
            ClipProvider.hasBegun = CountDownLatch(1)
            ClipProvider.wasCancelled = CountDownLatch(1)
            player.open("${ClipProvider.ADDRESS}/slow")
            assertTrue(ClipProvider.hasBegun.await(5, TimeUnit.SECONDS))
            player.seek(2.seconds) // waits with it, and goes with it
            if (close) player.close() else assertPlays("file:///android_asset/Clip.mp4")
            assertTrue(ClipProvider.wasCancelled.await(5, TimeUnit.SECONDS))
        }
    }

    @Test
    fun whatHappensMeanwhileIsNotLost(): Unit = runBlocking {
        // The seek overtakes the file, which another app hands out a bit later.
        player.open("${ClipProvider.ADDRESS}/pipe")
        val number = player.seek(3.seconds)
        player.awaitReady(number)
        assertTrue(checkNotNull(player.position) >= 3.seconds)
    }

    @Test
    fun aPlaylistDoesNotReachTheFilesOfTheApp() {
        val files = LocalFiles(context)
        val secret = Uri.fromFile(File(context.filesDir, "secret")).toString()
        val shared = "file:///sdcard/Download"
        // The own playlist of the app may name what it wants, and all others only what is as public as they are.
        assertTrue(files.mayName(secret, base = Uri.fromFile(File(context.cacheDir, "list.m3u8")).toString()))
        assertTrue(files.mayName("$shared/1.ts", base = "$shared/list.m3u8"))
        assertTrue(files.mayName("data:text/plain,key", base = "https://example.com/list.m3u8"))
        assertTrue(files.mayName("content://films/1.ts", base = "content://films/list.m3u8"))
        assertFalse(files.mayName(secret, base = "$shared/list.m3u8"))
        assertFalse(files.mayName("file:///storage/..${context.dataDir}/secret", base = "$shared/list.m3u8"))
        assertFalse(files.mayName("file:///proc/self/root${context.dataDir}/secret", base = "$shared/list.m3u8"))
        assertFalse(files.mayName(secret, base = "https://example.com/list.m3u8"))
        assertFalse(files.mayName("$shared/1.ts", base = "https://example.com/list.m3u8"))
        assertFalse(files.mayName("content://contacts/1", base = "content://films/list.m3u8"))
        assertFalse(files.mayName(secret, base = "content://films/list.m3u8"))
    }

    @Test
    fun aPublicPlaylistThatNamesOneFails(): Unit = runBlocking {
        val secret = File(context.filesDir, "secret.ts").apply { writeText("password") }
        val list = File(context.externalCacheDir, "list.m3u8")
        list.writeText("#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\n${Uri.fromFile(secret)}\n#EXT-X-ENDLIST\n")
        player.open(list.path)
        val error = player.awaitPhase(News.Status.Phase.Failed).failure
        assertEquals(AccessProblem.Permission, assertIs<XvpException.Blocked>(error).problem)
    }

    @Test
    fun whatIsInAFileCanBeChosen(): Unit = runBlocking {
        player.engine.prefer(PlaybackPreferences(audioLanguages = listOf("fr")), view = null)
        player.open("file:///android_asset/Tracks.mkv")
        val offer = checkNotNull(player.await("chosen") { sound != null && offer != null }.offer)
        assertEquals(listOf("en", "fr"), offer.sounds.map { it.language })
        assertEquals(1, player.now.sound)
        assertEquals(listOf("en"), offer.subtitles.map { it.language })
        player.engine.send(Command.ShowSubtitles(SubtitleChoice.Track(0)))
        val words = player.await("words") { cues.isNotEmpty() }.cues
        assertTrue(words.single().text.isNotBlank())
        player.engine.send(Command.ShowSubtitles(SubtitleChoice.Off))
        player.await("no words") { cues.isEmpty() && subtitles == null }
        player.engine.send(Command.Select(Lane.Sound, 0))
        player.await("English") { sound == 0 }
        player.awaitPhase(News.Status.Phase.Ended)
    }
}
