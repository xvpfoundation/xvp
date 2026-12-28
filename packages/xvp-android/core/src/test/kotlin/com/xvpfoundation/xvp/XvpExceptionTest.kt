package com.xvpfoundation.xvp

import android.content.Context
import android.content.res.Configuration
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.ObjectInputStream
import java.io.ObjectOutputStream
import java.util.Locale
import kotlin.test.Test
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class XvpExceptionTest {

    private val cause = IOException("Unable to resolve host \"server.example\"")
    private val all =
        listOf(
            XvpException.Network(cause = cause),
            XvpException.Network(isTimeout = true),
            XvpException.Http(404, RequestPurpose.Manifest),
            XvpException.Http(410),
            XvpException.Http(403, RequestPurpose.Key),
            XvpException.Http(503, retryAfter = 5.seconds),
            XvpException.Blocked(AccessProblem.ClearText, cause),
            XvpException.Blocked(AccessProblem.LocalNetwork),
            XvpException.Blocked(AccessProblem.Permission),
            XvpException.Blocked(AccessProblem.RefusedByApp),
            XvpException.Unsupported(listOf("video/dolby-vision", "audio/vnd.dts"), playsWithFfmpeg = true),
            XvpException.Damaged("no moov box"),
            XvpException.Output("c2.qti.hevc.decoder", "-10000"),
            XvpException.Storage(cause = cause),
            XvpException.Download(DownloadProblem.Live),
            XvpException.Download(DownloadProblem.Length),
            XvpException.Download(DownloadProblem.Space),
            XvpException.NativeLibrary(listOf("armeabi-v7a", "armeabi")),
            XvpException.Internal("attempt to divide by zero"),
        )

    @Test
    fun codesStayAsTheyAre() {
        val codes = all.associate { it.code to it.canRetry }
        val expected =
            mapOf(
                "network.lost" to true,
                "network.timeout" to true,
                "http.404" to false,
                "http.410" to false,
                "http.403" to false,
                "http.503" to true,
                "blocked.clear-text" to false,
                "blocked.local-network" to true, // the viewer can allow it at any time
                "blocked.permission" to false,
                "blocked.app" to false,
                "format.unsupported" to false,
                "media.damaged" to false,
                "output.failed" to true,
                "storage.failed" to false,
                "download.live" to false,
                "download.length" to false,
                "download.space" to true, // the viewer can make room
                "native.missing" to false,
                "internal" to true,
            )
        assertEquals(expected, codes)
    }

    @Test
    fun aServerThatIsBusyCanBeAskedAgain() {
        val answers = listOf(400, 401, 403, 404, 408, 410, 429, 500, 502, 503, 504)
        assertEquals(listOf(408, 429, 500, 502, 503, 504), answers.filter { XvpException.Http(it).canRetry })
    }

    @Test
    fun theMessageDependsOnlyOnTheCode() {
        assertEquals(XvpException.Damaged("one").message, XvpException.Damaged("two").message)
        assertEquals(XvpException.Http(404).message, XvpException.Http(404, RequestPurpose.Key, 5.seconds).message)
        assertContains(XvpException.NativeLibrary().message.orEmpty(), "libxvp_android.so")
    }

    @Test
    fun whatDiffersIsInTheAttributes() {
        assertEquals(emptyMap(), XvpException.Network().attributes)
        assertEquals(mapOf("status" to "404", "purpose" to "Media"), XvpException.Http(404).attributes)
        assertEquals(
            mapOf("status" to "503", "purpose" to "Key", "retryAfter" to "5s"),
            XvpException.Http(503, RequestPurpose.Key, 5.seconds).attributes,
        )
        assertEquals(
            mapOf("missing" to "video/x, audio/y", "playsWithFfmpeg" to "false"),
            XvpException.Unsupported(listOf("video/x", "audio/y")).attributes,
        )
        assertEquals(mapOf("device" to "c2.x", "detail" to "-1"), XvpException.Output("c2.x", "-1").attributes)
        assertEquals(mapOf("abis" to "x86"), XvpException.NativeLibrary(listOf("x86")).attributes)
    }

    @Test
    fun aLogNamesTheCodeAndNoServer() {
        assertEquals(
            "XvpException(http.404, status=404, purpose=Manifest): " +
                "The server refused the request. For 401 and 403 see MediaLoader.preparing.",
            XvpException.Http(404, RequestPurpose.Manifest).toString(),
        )
        for (error in all) assertTrue("server.example" !in "$error ${error.message} ${error.attributes}", "$error")
    }

    @Test
    fun viewersReadTheirOwnLanguage() {
        val texts =
            listOf("en", "ar").associateWith { language ->
                all.map { it.userMessage(context(language)) }
            }
        for (language in listOf("de", "fr", "es")) {
            assertEquals(texts.getValue("en"), all.map { it.userMessage(context(language)) })
        }
        for ((language, own) in texts) {
            assertTrue(own.none { it.isBlank() || '%' in it }, language)
            assertEquals(all.size, own.toSet().size, language) // each says something else
            assertTrue(own.all { it.last() in ".!" }, language)
            if (language != "en") assertTrue(own.intersect(texts.getValue("en").toSet()).isEmpty(), language)
        }
    }

    @Test
    fun aViewerCanTellSupportTheNumber() {
        val error = XvpException.Http(404)
        assertEquals("The server does not have this file (404).", error.userMessage(context("en")))
        assertEquals("The server does not have this file (404).", error.userMessage(context("de")))
        assertEquals("الملف غير موجود على الخادم (404).", error.userMessage(context("ar-EG")))
        assertEquals("The server refused the request (403).", XvpException.Http(403).userMessage(context("fr-CA")))
        // Nobody has translated it yet.
        assertEquals("The server cannot be reached.", XvpException.Network().userMessage(context("ja")))
    }

    @Test
    fun aFailureFitsIntoASavedState() {
        for (error in all) {
            val bytes = ByteArrayOutputStream().also { ObjectOutputStream(it).writeObject(error) }.toByteArray()
            val saved = assertIs<XvpException>(ObjectInputStream(ByteArrayInputStream(bytes)).readObject())
            assertEquals(error.code, saved.code)
            assertEquals(error.message, saved.message)
            assertEquals(error.attributes - "retryAfter", saved.attributes)
            assertEquals(error.userMessage(context("en")), saved.userMessage(context("en")))
        }
    }

    private fun context(language: String): Context {
        val app = RuntimeEnvironment.getApplication()
        val configuration = Configuration(app.resources.configuration)
        configuration.setLocale(Locale.forLanguageTag(language))
        return app.createConfigurationContext(configuration)
    }
}
